//! The encoder's session: what kind of stream it makes, and the parameter
//! sets a player needs ahead of it.

use ash::vk;
use ash::vk::native as std_video;

use super::super::{Error, call};
use super::gpu::Gpu;
use super::group::Frame;

/// What the encoder reads and keeps.
pub const NV12: vk::Format = vk::Format::G8_B8R8_2PLANE_420_UNORM;

pub struct Session {
    pub raw: vk::VideoSessionKHR,
    pub parameters: vk::VideoSessionParametersKHR,
    /// The parameter sets, as they stand in a stream.
    pub head: Vec<u8>,
    /// What sizes of a stream's memory are multiples of.
    pub alignment: u64,
}

/// Hands `use_it` the kind of stream clips are: H.264, High, 8 bits.
pub fn with_profile<T>(use_it: impl FnOnce(vk::VideoProfileInfoKHR<'_>) -> T) -> T {
    let mut h264 = vk::VideoEncodeH264ProfileInfoKHR::default()
        .std_profile_idc(std_video::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH);
    let mut hints = vk::VideoEncodeUsageInfoKHR::default()
        .video_usage_hints(vk::VideoEncodeUsageFlagsKHR::RECORDING)
        .video_content_hints(vk::VideoEncodeContentFlagsKHR::RENDERED)
        .tuning_mode(vk::VideoEncodeTuningModeKHR::LOW_LATENCY);
    let eight = vk::VideoComponentBitDepthFlagsKHR::TYPE_8;
    use_it(
        vk::VideoProfileInfoKHR::default()
            .video_codec_operation(vk::VideoCodecOperationFlagsKHR::ENCODE_H264)
            .chroma_subsampling(vk::VideoChromaSubsamplingFlagsKHR::TYPE_420)
            .luma_bit_depth(eight)
            .chroma_bit_depth(eight)
            .push_next(&mut h264)
            .push_next(&mut hints),
    )
}

fn extent((width, height): (u32, u32)) -> vk::Extent2D {
    vk::Extent2D { width, height }
}

impl Session {
    pub fn new(gpu: &Gpu, frame: Frame, rate: u32) -> Result<Self, Error> {
        let (raw, alignment) = with_profile(|profile| open(gpu, &profile, frame))?;
        bind(gpu, raw)?;
        let parameters = parameters(gpu, raw, frame, rate)?;
        Ok(Session {
            raw,
            parameters,
            head: head(gpu, parameters)?,
            alignment,
        })
    }
}

/// The session, if the encoder can do pictures of this size.
fn open(
    gpu: &Gpu,
    profile: &vk::VideoProfileInfoKHR<'_>,
    frame: Frame,
) -> Result<(vk::VideoSessionKHR, u64), Error> {
    let mut of_h264 = vk::VideoEncodeH264CapabilitiesKHR::default();
    let mut of_encode = vk::VideoEncodeCapabilitiesKHR::default();
    let mut can = vk::VideoCapabilitiesKHR::default()
        .push_next(&mut of_encode)
        .push_next(&mut of_h264);
    let ask = gpu.asked.fp().get_physical_device_video_capabilities_khr;
    // SAFETY: a live device; the chain is what this codec's answer takes.
    let said = unsafe { ask(gpu.physical, profile, &mut can) };
    call("vkGetPhysicalDeviceVideoCapabilitiesKHR", said.result())?;
    let (header, alignment) = (
        can.std_header_version,
        can.min_bitstream_buffer_size_alignment.max(1),
    );
    let (w, h) = frame.coded;
    let (least, most) = (can.min_coded_extent, can.max_coded_extent);
    if w < least.width || h < least.height || w > most.width || h > most.height {
        return Err(Error::NoEncoder("the encoder takes no picture this size"));
    }
    let info = vk::VideoSessionCreateInfoKHR::default()
        .queue_family_index(gpu.encoding.family)
        .video_profile(profile)
        .picture_format(NV12)
        .reference_picture_format(NV12)
        .max_coded_extent(extent(frame.coded))
        .max_dpb_slots(2)
        .max_active_reference_pictures(1)
        .std_header_version(&header);
    let mut session = vk::VideoSessionKHR::null();
    let create = gpu.video.fp().create_video_session_khr;
    // SAFETY: as above.
    let made = unsafe { create(gpu.raw.handle(), &info, std::ptr::null(), &mut session) };
    call("vkCreateVideoSessionKHR", made.result())?;
    gpu.keep_session(session);
    Ok((session, alignment))
}

/// Gives the session the memory it asks for.
fn bind(gpu: &Gpu, session: vk::VideoSessionKHR) -> Result<(), Error> {
    let name = "vkGetVideoSessionMemoryRequirementsKHR";
    let ask = gpu.video.fp().get_video_session_memory_requirements_khr;
    let device = gpu.raw.handle();
    let mut count = 0;
    // SAFETY: a session of this device; without an array it only counts.
    let said = unsafe { ask(device, session, &mut count, std::ptr::null_mut()) };
    call(name, said.result())?;
    let mut needs = vec![vk::VideoSessionMemoryRequirementsKHR::default(); count as usize];
    // SAFETY: the array holds `count`.
    let said = unsafe { ask(device, session, &mut count, needs.as_mut_ptr()) };
    call(name, said.result())?;
    let mut binds = Vec::new();
    for need in &needs {
        let memory = gpu.allocate(need.memory_requirements, vk::MemoryPropertyFlags::empty())?;
        binds.push(
            vk::BindVideoSessionMemoryInfoKHR::default()
                .memory_bind_index(need.memory_bind_index)
                .memory(memory)
                .memory_size(need.memory_requirements.size),
        );
    }
    let bind = gpu.video.fp().bind_video_session_memory_khr;
    // SAFETY: memory allocated for each of its needs, bound once.
    let bound = unsafe { bind(device, session, binds.len() as u32, binds.as_ptr()) };
    call("vkBindVideoSessionMemoryKHR", bound.result())
}

/// Names the colours, BT.709 in the limited range, and the rate.
fn usability(rate: u32) -> std_video::StdVideoH264SequenceParameterSetVui {
    // SAFETY: plain numbers and a null pointer, for all of which zero is good.
    let mut vui: std_video::StdVideoH264SequenceParameterSetVui = unsafe { std::mem::zeroed() };
    vui.flags._bitfield_1 =
        std_video::StdVideoH264SpsVuiFlags::new_bitfield_1(0, 0, 0, 1, 0, 1, 0, 1, 1, 0, 0, 0);
    vui.video_format = 5;
    (
        vui.colour_primaries,
        vui.transfer_characteristics,
        vui.matrix_coefficients,
    ) = (1, 1, 1);
    (vui.num_units_in_tick, vui.time_scale) = (1, 2 * rate);
    vui
}

fn parameters(
    gpu: &Gpu,
    session: vk::VideoSessionKHR,
    frame: Frame,
    rate: u32,
) -> Result<vk::VideoSessionParametersKHR, Error> {
    let vui = usability(rate);
    let (right, below) = frame.cut();
    let cut = u32::from(right + below > 0);
    // SAFETY: as in `usability`, here and for the picture's set.
    let mut sps: std_video::StdVideoH264SequenceParameterSet = unsafe { std::mem::zeroed() };
    sps.flags._bitfield_1 = std_video::StdVideoH264SpsFlags::new_bitfield_1(
        0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, cut, 0, 1,
    );
    sps.profile_idc = std_video::StdVideoH264ProfileIdc_STD_VIDEO_H264_PROFILE_IDC_HIGH;
    sps.level_idc = match frame.level_5_2 {
        false => std_video::StdVideoH264LevelIdc_STD_VIDEO_H264_LEVEL_IDC_5_1,
        true => std_video::StdVideoH264LevelIdc_STD_VIDEO_H264_LEVEL_IDC_5_2,
    };
    sps.chroma_format_idc =
        std_video::StdVideoH264ChromaFormatIdc_STD_VIDEO_H264_CHROMA_FORMAT_IDC_420;
    (
        sps.log2_max_frame_num_minus4,
        sps.log2_max_pic_order_cnt_lsb_minus4,
    ) = (4, 4);
    sps.max_num_ref_frames = 1;
    sps.pic_width_in_mbs_minus1 = frame.coded.0 / 16 - 1;
    sps.pic_height_in_map_units_minus1 = frame.coded.1 / 16 - 1;
    // Counted in pixels of colour, which are two wide and high.
    (sps.frame_crop_right_offset, sps.frame_crop_bottom_offset) = (right / 2, below / 2);
    sps.pSequenceParameterSetVui = &vui;
    // SAFETY: as above.
    let mut pps: std_video::StdVideoH264PictureParameterSet = unsafe { std::mem::zeroed() };
    // 8x8 transforms, deblocking said per slice, CABAC.
    pps.flags._bitfield_1 = std_video::StdVideoH264PpsFlags::new_bitfield_1(1, 0, 0, 1, 0, 0, 1, 0);
    let (spss, ppss) = ([sps], [pps]);
    let add = vk::VideoEncodeH264SessionParametersAddInfoKHR::default()
        .std_sp_ss(&spss)
        .std_pp_ss(&ppss);
    let mut of_h264 = vk::VideoEncodeH264SessionParametersCreateInfoKHR::default()
        .max_std_sps_count(1)
        .max_std_pps_count(1)
        .parameters_add_info(&add);
    let info = vk::VideoSessionParametersCreateInfoKHR::default()
        .video_session(session)
        .push_next(&mut of_h264);
    let mut made = vk::VideoSessionParametersKHR::null();
    let create = gpu.video.fp().create_video_session_parameters_khr;
    // SAFETY: a live session; all `info` leads to lives across the call.
    let said = unsafe { create(gpu.raw.handle(), &info, std::ptr::null(), &mut made) };
    call("vkCreateVideoSessionParametersKHR", said.result())?;
    gpu.keep_parameters(made);
    Ok(made)
}

/// The parameter sets as the driver writes them.
fn head(gpu: &Gpu, parameters: vk::VideoSessionParametersKHR) -> Result<Vec<u8>, Error> {
    let name = "vkGetEncodedVideoSessionParametersKHR";
    let mut which = vk::VideoEncodeH264SessionParametersGetInfoKHR::default()
        .write_std_sps(true)
        .write_std_pps(true);
    let info = vk::VideoEncodeSessionParametersGetInfoKHR::default()
        .video_session_parameters(parameters)
        .push_next(&mut which);
    let get = gpu.encoder.fp().get_encoded_video_session_parameters_khr;
    let (device, none) = (gpu.raw.handle(), std::ptr::null_mut());
    let mut length = 0;
    // SAFETY: live parameters; without memory it only tells the length.
    let said = unsafe { get(device, &info, none, &mut length, std::ptr::null_mut()) };
    call(name, said.result())?;
    let mut head = vec![0u8; length];
    // SAFETY: the memory has that length.
    let said = unsafe { get(device, &info, none, &mut length, head.as_mut_ptr().cast()) };
    call(name, said.result())?;
    head.truncate(length);
    Ok(head)
}
