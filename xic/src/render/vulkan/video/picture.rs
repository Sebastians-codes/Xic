//! One picture's turn through the encoder: its colours are copied in, and it
//! is encoded from the one before or from nothing.

use ash::vk;
use ash::vk::native as std_video;

use super::super::{Error, call};
use super::gpu::{Gpu, whole};
use super::group::{Frame, GROUP, Place};
use super::session::{NV12, Session, with_profile};

/// The most one picture may take.
const STREAM: u64 = 8 << 20;

pub struct Pictures {
    input: vk::Image,
    input_view: vk::ImageView,
    /// The last picture as a player will see it, and the one being made.
    kept: vk::Image,
    kept_views: [vk::ImageView; 2],
    stream: vk::Buffer,
    pub memory: vk::DeviceMemory,
    pub size: u64,
    pub feedback: vk::QueryPool,
    commands: vk::CommandBuffer,
    frame: Frame,
    bits: u64,
    rate: u32,
}

fn nv12(frame: Frame, usage: vk::ImageUsageFlags) -> vk::ImageCreateInfo<'static> {
    let (width, height) = frame.coded;
    vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(NV12)
        .extent(vk::Extent3D {
            width,
            height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .usage(usage)
}

fn feedback(gpu: &Gpu, mut profile: vk::VideoProfileInfoKHR<'_>) -> Result<vk::QueryPool, Error> {
    use vk::VideoEncodeFeedbackFlagsKHR as Feedback;
    let mut said = vk::QueryPoolVideoEncodeFeedbackCreateInfoKHR::default().encode_feedback_flags(
        Feedback::BITSTREAM_BUFFER_OFFSET | Feedback::BITSTREAM_BYTES_WRITTEN,
    );
    // The pool's chain holds the profile, and the profile's its own.
    said.p_next = (&raw mut profile).cast();
    let mut info = vk::QueryPoolCreateInfo::default()
        .query_type(vk::QueryType::VIDEO_ENCODE_FEEDBACK_KHR)
        .query_count(1);
    info.p_next = (&raw const said).cast();
    gpu.queries(&info)
}

/// What a picture is told of itself where another is made from it.
fn reference(place: u32) -> std_video::StdVideoEncodeH264ReferenceInfo {
    // SAFETY: plain numbers, for all of which zero is good.
    let mut info: std_video::StdVideoEncodeH264ReferenceInfo = unsafe { std::mem::zeroed() };
    info.primary_pic_type = kind(place == 0);
    (info.FrameNum, info.PicOrderCnt) = (place, place.cast_signed() * 2);
    info
}

fn kind(alone: bool) -> std_video::StdVideoH264PictureType {
    match alone {
        true => std_video::StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_IDR,
        false => std_video::StdVideoH264PictureType_STD_VIDEO_H264_PICTURE_TYPE_P,
    }
}

impl Pictures {
    /// Of `rate` a second, taking `bits` a second.
    pub fn new(
        gpu: &Gpu,
        session: &Session,
        frame: Frame,
        rate: u32,
        bits: u64,
    ) -> Result<Self, Error> {
        with_profile(|profile| {
            let profiles = [profile];
            let list = || vk::VideoProfileListInfoKHR::default().profiles(&profiles);
            use vk::ImageUsageFlags as Usage;
            let (mut one, mut two, mut three) = (list(), list(), list());
            let usage = Usage::VIDEO_ENCODE_SRC_KHR | Usage::TRANSFER_DST;
            let input = gpu.image(&nv12(frame, usage).push_next(&mut one))?;
            let kept = nv12(frame, Usage::VIDEO_ENCODE_DPB_KHR).array_layers(2);
            let kept = gpu.image(&kept.push_next(&mut two))?;
            let size = STREAM.next_multiple_of(session.alignment);
            let info = vk::BufferCreateInfo::default()
                .size(size)
                .usage(vk::BufferUsageFlags::VIDEO_ENCODE_DST_KHR)
                .push_next(&mut three);
            use vk::MemoryPropertyFlags as Memory;
            let read = Memory::HOST_VISIBLE | Memory::HOST_CACHED | Memory::HOST_COHERENT;
            let (stream, memory) = gpu.buffer(&info, read)?;
            Ok(Pictures {
                input,
                input_view: gpu.view(input, NV12, 0)?,
                kept,
                kept_views: [gpu.view(kept, NV12, 0)?, gpu.view(kept, NV12, 1)?],
                stream,
                memory,
                size,
                feedback: feedback(gpu, profile)?,
                commands: gpu.commands(gpu.encoding)?,
                frame,
                bits,
                rate,
            })
        })
    }

    fn extent(&self) -> vk::Extent2D {
        let (width, height) = self.frame.coded;
        vk::Extent2D { width, height }
    }

    /// Encodes what is in `nv12` once `ready` is signalled; `done` is then.
    pub fn start(
        &self,
        gpu: &Gpu,
        session: &Session,
        nv12: vk::Buffer,
        place: Place,
        (ready, done): (Option<vk::Semaphore>, vk::Fence),
    ) -> Result<(), Error> {
        let (vk, commands) = (&gpu.raw, self.commands);
        let once = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the picture before was waited for, so the commands are not
        // in use; all they name lives as long as the device.
        unsafe {
            let begun = vk.begin_command_buffer(commands, &once);
            call("vkBeginCommandBuffer", begun)?;
            self.copy_in(gpu, nv12, place.fresh);
            vk.cmd_reset_query_pool(commands, self.feedback, 0, 1);
        }
        self.code(gpu, session, place);
        let (commands, ready) = ([commands], Vec::from_iter(ready));
        let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
        let stages = &stages[..ready.len()];
        let submit = [vk::SubmitInfo::default()
            .command_buffers(&commands)
            .wait_semaphores(&ready)
            .wait_dst_stage_mask(stages)];
        // SAFETY: as above.
        unsafe {
            call("vkEndCommandBuffer", vk.end_command_buffer(commands[0]))?;
            let sent = vk.queue_submit(gpu.encoding.raw, &submit, done);
            call("vkQueueSubmit", sent)
        }
    }

    fn turn(
        &self,
        gpu: &Gpu,
        image: vk::Image,
        layers: u32,
        from: vk::ImageLayout,
        to: vk::ImageLayout,
    ) {
        let all = vk::PipelineStageFlags2::ALL_COMMANDS;
        let barrier = [vk::ImageMemoryBarrier2::default()
            .image(image)
            .old_layout(from)
            .new_layout(to)
            .src_stage_mask(all)
            .dst_stage_mask(all)
            .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
            .dst_access_mask(vk::AccessFlags2::MEMORY_READ | vk::AccessFlags2::MEMORY_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .subresource_range(whole(0, layers))];
        let info = vk::DependencyInfo::default().image_memory_barriers(&barrier);
        // SAFETY: commands being recorded, and an image of the same device.
        unsafe { gpu.raw.cmd_pipeline_barrier2(self.commands, &info) };
    }

    fn copy_in(&self, gpu: &Gpu, nv12: vk::Buffer, fresh: bool) {
        use vk::ImageLayout as Layout;
        let (w, h) = self.frame.coded;
        let written = Layout::TRANSFER_DST_OPTIMAL;
        self.turn(gpu, self.input, 1, Layout::UNDEFINED, written);
        let plane = |aspect, offset, by| {
            let layers = vk::ImageSubresourceLayers::default()
                .aspect_mask(aspect)
                .layer_count(1);
            vk::BufferImageCopy::default()
                .buffer_offset(offset)
                .image_subresource(layers)
                .image_extent(vk::Extent3D {
                    width: w / by,
                    height: h / by,
                    depth: 1,
                })
        };
        let copies = [
            plane(vk::ImageAspectFlags::PLANE_0, 0, 1),
            plane(
                vk::ImageAspectFlags::PLANE_1,
                u64::from(w) * u64::from(h),
                2,
            ),
        ];
        // SAFETY: commands being recorded; the buffer holds both planes.
        unsafe {
            gpu.raw
                .cmd_copy_buffer_to_image(self.commands, nv12, self.input, written, &copies);
        }
        self.turn(gpu, self.input, 1, written, Layout::VIDEO_ENCODE_SRC_KHR);
        let held = Layout::VIDEO_ENCODE_DPB_KHR;
        let before = if fresh { Layout::UNDEFINED } else { held };
        self.turn(gpu, self.kept, 2, before, held);
    }

    fn code(&self, gpu: &Gpu, session: &Session, place: Place) {
        let resource = |slot: usize| {
            vk::VideoPictureResourceInfoKHR::default()
                .coded_extent(self.extent())
                .image_view_binding(self.kept_views[slot])
        };
        let (new, old) = (resource(place.slot), resource(1 - place.slot));
        let new_std = reference(place.number);
        let old_std = reference(place.number.saturating_sub(1));
        let mut new_h264 =
            vk::VideoEncodeH264DpbSlotInfoKHR::default().std_reference_info(&new_std);
        let mut old_h264 =
            vk::VideoEncodeH264DpbSlotInfoKHR::default().std_reference_info(&old_std);
        let new_slot = vk::VideoReferenceSlotInfoKHR::default()
            .slot_index(place.slot as i32)
            .picture_resource(&new)
            .push_next(&mut new_h264);
        let old_slot = vk::VideoReferenceSlotInfoKHR::default()
            .slot_index(1 - place.slot as i32)
            .picture_resource(&old)
            .push_next(&mut old_h264);
        // As the coding begins the new picture has no slot yet.
        let bound = [new_slot.slot_index(-1), old_slot];
        let bound = if place.alone() {
            &bound[..1]
        } else {
            &bound[..]
        };
        self.begin(gpu, session, bound, place.fresh);
        self.encode(gpu, place, &new_slot, &[old_slot]);
        let end = vk::VideoEndCodingInfoKHR::default();
        // SAFETY: ends what `begin` began.
        unsafe { (gpu.video.fp().cmd_end_video_coding_khr)(self.commands, &end) };
    }

    /// Begins the coding, and has the encoder start over if `fresh`.
    fn begin(
        &self,
        gpu: &Gpu,
        session: &Session,
        bound: &[vk::VideoReferenceSlotInfoKHR<'_>],
        fresh: bool,
    ) {
        // NVIDIA's driver (620.85) refuses the whole command buffer without
        // this one, empty as it is.
        let mut of_layer = vk::VideoEncodeH264RateControlLayerInfoKHR::default();
        let layer = [vk::VideoEncodeRateControlLayerInfoKHR::default()
            .push_next(&mut of_layer)
            .average_bitrate(self.bits)
            .max_bitrate(self.bits)
            .frame_rate_numerator(self.rate)
            .frame_rate_denominator(1)];
        use vk::VideoEncodeH264RateControlFlagsKHR as Pattern;
        let mut group = vk::VideoEncodeH264RateControlInfoKHR::default()
            .flags(Pattern::REGULAR_GOP | Pattern::REFERENCE_PATTERN_FLAT)
            .gop_frame_count(GROUP)
            .idr_period(GROUP)
            .temporal_layer_count(1);
        let mut control = vk::VideoEncodeRateControlInfoKHR::default()
            .rate_control_mode(vk::VideoEncodeRateControlModeFlagsKHR::CBR)
            .layers(&layer)
            .virtual_buffer_size_in_ms(1000)
            .initial_virtual_buffer_size_in_ms(500);
        control.p_next = (&raw mut group).cast();
        let mut begin = vk::VideoBeginCodingInfoKHR::default()
            .video_session(session.raw)
            .video_session_parameters(session.parameters)
            .reference_slots(bound);
        if !fresh {
            begin.p_next = (&raw const control).cast();
        }
        let video = gpu.video.fp();
        // SAFETY: commands being recorded; all this leads to lives across the
        // calls.
        unsafe { (video.cmd_begin_video_coding_khr)(self.commands, &begin) };
        if fresh {
            use vk::VideoCodingControlFlagsKHR as Control;
            let mut set = vk::VideoCodingControlInfoKHR::default()
                .flags(Control::RESET | Control::ENCODE_RATE_CONTROL);
            set.p_next = (&raw const control).cast();
            // SAFETY: as above.
            unsafe { (video.cmd_control_video_coding_khr)(self.commands, &set) };
        }
    }

    fn encode(
        &self,
        gpu: &Gpu,
        place: Place,
        new_slot: &vk::VideoReferenceSlotInfoKHR<'_>,
        old_slot: &[vk::VideoReferenceSlotInfoKHR<'_>],
    ) {
        use std_video as s;
        let alone = place.alone();
        // SAFETY: plain numbers and null pointers, for all of which zero is
        // good, here and below.
        let mut lists: s::StdVideoEncodeH264ReferenceListsInfo = unsafe { std::mem::zeroed() };
        (lists.RefPicList0, lists.RefPicList1) = ([0xff; 32], [0xff; 32]);
        if !alone {
            lists.RefPicList0[0] = 1 - place.slot as u8;
        }
        // SAFETY: as above.
        let mut picture: s::StdVideoEncodeH264PictureInfo = unsafe { std::mem::zeroed() };
        picture.flags._bitfield_1 =
            s::StdVideoEncodeH264PictureInfoFlags::new_bitfield_1(alone.into(), 1, 0, 0, 0, 0);
        picture.idr_pic_id = place.group;
        picture.primary_pic_type = kind(alone);
        let number = place.number;
        (picture.frame_num, picture.PicOrderCnt) = (number, number.cast_signed() * 2);
        picture.pRefLists = &lists;
        // SAFETY: as above.
        let mut slice: s::StdVideoEncodeH264SliceHeader = unsafe { std::mem::zeroed() };
        slice.slice_type = match alone {
            true => s::StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_I,
            false => s::StdVideoH264SliceType_STD_VIDEO_H264_SLICE_TYPE_P,
        };
        let slices = [vk::VideoEncodeH264NaluSliceInfoKHR::default().std_slice_header(&slice)];
        let mut of_picture = vk::VideoEncodeH264PictureInfoKHR::default()
            .nalu_slice_entries(&slices)
            .std_picture_info(&picture);
        let source = vk::VideoPictureResourceInfoKHR::default()
            .coded_extent(self.extent())
            .image_view_binding(self.input_view);
        let mut info = vk::VideoEncodeInfoKHR::default()
            .dst_buffer(self.stream)
            .dst_buffer_range(self.size)
            .src_picture_resource(source)
            .setup_reference_slot(new_slot)
            .push_next(&mut of_picture);
        if !alone {
            info = info.reference_slots(old_slot);
        }
        let (vk, commands) = (&gpu.raw, self.commands);
        // SAFETY: commands being recorded, between begin and end of coding.
        unsafe {
            vk.cmd_begin_query(commands, self.feedback, 0, vk::QueryControlFlags::empty());
            (gpu.encoder.fp().cmd_encode_video_khr)(commands, &info);
            vk.cmd_end_query(commands, self.feedback, 0);
        }
    }
}
