//! The command buffers and their submission: each image's draw, recorded once
//! and submitted again for every frame; the copies into textures, recorded
//! when there are any; and a copy that reads a picture back. With them the
//! fence that says a submission is done and the two timestamps around the
//! drawing.

use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::Duration;

use ash::vk;

use super::buffer::{Buffer, Frame};
use super::device::Device;
use super::image::{Image, colour_range, extent};
use super::pipeline::Pipeline;
use super::signal::Signal;
use super::{Error, call, select};
use crate::backend::poll::PollSet;
use crate::backend::waiter::Waiter;

/// A frame that takes longer than this is a broken GPU.
const LIMIT: u64 = Duration::from_secs(2).as_nanos() as u64;

pub struct Commands {
    device: ash::Device,
    queue: vk::Queue,
    family: u32,
    pub pool: vk::CommandPool,
    /// Recorded for each frame that needs them: what comes before the draw
    /// and after it.
    pub upload: vk::CommandBuffer,
    pub after: vk::CommandBuffer,
    /// For what happens once: reading back and a new image's first layout.
    once: vk::CommandBuffer,
    fence: vk::Fence,
    times: vk::QueryPool,
    /// Signalled by frames drawn into shared images, if the GPU can say so.
    signal: Option<Signal>,
    /// The fence of the last such frame, until taken.
    exported: Option<OwnedFd>,
    /// Where such frames cannot be fenced, the thread that waits for them.
    waiter: Option<Waiter>,
    /// It waits for the last submission: the fence is its until it says.
    watched: bool,
    /// The next wait is to fail.
    spoilt: bool,
}

impl Drop for Commands {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored). Destroying the pool
        // frees its buffers.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.signal = None;
            // Joined before the fence it waits on goes.
            self.waiter = None;
            self.device.destroy_query_pool(self.times, None);
            self.device.destroy_fence(self.fence, None);
            self.device.destroy_command_pool(self.pool, None);
        }
    }
}

impl Commands {
    pub fn new(device: &Device) -> Result<Self, Error> {
        let mut commands = Commands {
            device: device.raw.clone(),
            queue: device.queue,
            family: device.family,
            pool: vk::CommandPool::null(),
            upload: vk::CommandBuffer::null(),
            after: vk::CommandBuffer::null(),
            once: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            times: vk::QueryPool::null(),
            signal: Signal::new(device),
            exported: None,
            waiter: None,
            watched: false,
            spoilt: false,
        };
        let pool = vk::CommandPoolCreateInfo::default()
            .queue_family_index(device.family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let times = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(2);
        // SAFETY: a live device; the infos live across the calls.
        unsafe {
            let raw = &device.raw;
            commands.pool = call("vkCreateCommandPool", raw.create_command_pool(&pool, None))?;
            let buffers = vk::CommandBufferAllocateInfo::default()
                .command_pool(commands.pool)
                .command_buffer_count(3);
            let buffers = call(
                "vkAllocateCommandBuffers",
                raw.allocate_command_buffers(&buffers),
            )?;
            (commands.upload, commands.once, commands.after) = (buffers[0], buffers[1], buffers[2]);
            let fence = vk::FenceCreateInfo::default();
            commands.fence = call("vkCreateFence", raw.create_fence(&fence, None))?;
            commands.times = call("vkCreateQueryPool", raw.create_query_pool(&times, None))?;
        }
        if commands.signal.is_none() && device.gpu.export {
            commands.waiter = Some(commands.fence_waiter()?);
        }
        Ok(commands)
    }

    /// A thread that waits on our fence when told to.
    fn fence_waiter(&self) -> Result<Waiter, Error> {
        let (device, fences) = (self.device.clone(), [self.fence]);
        // SAFETY: the fence outlives the thread, which is joined before it is
        // destroyed, and the thread waits only while a submission is in
        // flight, during which no one resets or submits it.
        let wait = move || unsafe { device.wait_for_fences(&fences, true, LIMIT) }.is_ok();
        Waiter::new(wait).map_err(|_| Error::Call("starting the waiter", vk::Result::ERROR_UNKNOWN))
    }

    /// Records into `cmd` what `fill` adds.
    ///
    /// # Safety
    /// `cmd` must not be in flight, and `fill` must record valid commands.
    unsafe fn record(
        &self,
        cmd: vk::CommandBuffer,
        fill: impl FnOnce(vk::CommandBuffer),
    ) -> Result<(), Error> {
        let begin = vk::CommandBufferBeginInfo::default();
        // SAFETY: the caller's.
        unsafe {
            call(
                "vkBeginCommandBuffer",
                self.device.begin_command_buffer(cmd, &begin),
            )?;
            fill(cmd);
            call("vkEndCommandBuffer", self.device.end_command_buffer(cmd))
        }
    }

    /// Records a new image's draw and its first layout.
    pub fn prepare(
        &mut self,
        image: &Image,
        frame: &Frame,
        pipeline: &Pipeline,
        textures: vk::DescriptorSet,
    ) -> Result<(), Error> {
        self.record_draw(image, frame, pipeline, textures)?;
        // SAFETY: the new image's own buffer, never submitted.
        unsafe {
            self.record(image.first, |cmd| {
                self.turn(cmd, image, Turn::First);
            })
        }
    }

    /// Records an image's draw, again if what it draws from changed. No
    /// submission of it may be pending.
    pub fn record_draw(
        &self,
        image: &Image,
        frame: &Frame,
        pipeline: &Pipeline,
        textures: vk::DescriptorSet,
    ) -> Result<(), Error> {
        // SAFETY: the image's own idle buffer (its pool lets it be recorded
        // again); the image, buffers, pipeline and set outlive every
        // submission of the recording.
        unsafe {
            self.record(image.draw, |cmd| {
                self.draw(cmd, image, frame, pipeline, textures);
            })
        }
    }

    /// # Safety
    /// `cmd` must be recording, and every handle belong to this device.
    unsafe fn draw(
        &self,
        cmd: vk::CommandBuffer,
        image: &Image,
        frame: &Frame,
        pipeline: &Pipeline,
        textures: vk::DescriptorSet,
    ) {
        let device = &self.device;
        let full = extent(image.size);
        let size = [full.width as f32, full.height as f32];
        let area = vk::Rect2D::default().extent(vk::Extent2D {
            width: full.width,
            height: full.height,
        });
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: size[0],
            height: size[1],
            min_depth: 0.0,
            max_depth: 1.0,
        };
        // What is not redrawn stays.
        let colour = [vk::RenderingAttachmentInfo::default()
            .image_view(image.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let rendering = vk::RenderingInfo::default()
            .render_area(area)
            .layer_count(1)
            .color_attachments(&colour);
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&size[0].to_ne_bytes());
        bytes[4..].copy_from_slice(&size[1].to_ne_bytes());
        // SAFETY: the caller's.
        unsafe {
            device.cmd_reset_query_pool(cmd, self.times, 0, 2);
            device.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.times, 0);
            self.turn(cmd, image, Turn::ToDraw);
            device.cmd_begin_rendering(cmd, &rendering);
            let graphics = vk::PipelineBindPoint::GRAPHICS;
            device.cmd_bind_pipeline(cmd, graphics, pipeline.raw);
            device.cmd_bind_descriptor_sets(cmd, graphics, pipeline.layout, 0, &[textures], &[]);
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[area]);
            device.cmd_bind_vertex_buffers(cmd, 0, &[frame.rectangles.raw], &[0]);
            let stage = vk::ShaderStageFlags::VERTEX;
            device.cmd_push_constants(cmd, pipeline.layout, stage, 0, &bytes);
            device.cmd_draw_indirect(cmd, frame.indirect.raw, 0, 1, 0);
            device.cmd_end_rendering(cmd);
            self.turn(cmd, image, Turn::ToRest);
            let last = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
            device.cmd_write_timestamp(cmd, last, self.times, 1);
        }
    }

    /// Moves an image between resting and being drawn. A shared one rests
    /// with the host: it is released to it and acquired back.
    ///
    /// # Safety
    /// `cmd` must be recording and `image` belong to this device.
    unsafe fn turn(&self, cmd: vk::CommandBuffer, image: &Image, turn: Turn) {
        use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};
        let drawing = Layout::COLOR_ATTACHMENT_OPTIMAL;
        let (from, to) = match turn {
            Turn::First => (Layout::UNDEFINED, image.rest()),
            Turn::ToDraw => (image.rest(), drawing),
            Turn::ToRest => (drawing, image.rest()),
        };
        let ours = self.family;
        let host = vk::QUEUE_FAMILY_FOREIGN_EXT;
        let (source, target) = match turn {
            _ if !image.shared => (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
            Turn::ToDraw => (host, ours),
            Turn::First | Turn::ToRest => (ours, host),
        };
        let written = Access::COLOR_ATTACHMENT_WRITE;
        let (wrote, reads) = match turn {
            Turn::First => (Access::empty(), Access::empty()),
            Turn::ToDraw => (Access::empty(), Access::COLOR_ATTACHMENT_READ | written),
            Turn::ToRest => (written, Access::TRANSFER_READ),
        };
        let barrier = vk::ImageMemoryBarrier::default()
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(wrote)
            .dst_access_mask(reads)
            .src_queue_family_index(source)
            .dst_queue_family_index(target)
            .image(image.raw)
            .subresource_range(colour_range());
        // SAFETY: the caller's.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                Stage::ALL_COMMANDS,
                Stage::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
    }

    /// Submits a frame: the image's draw, with what was recorded before and
    /// after it.
    pub fn submit_frame(&mut self, image: &Image, before: bool, after: bool) -> Result<(), Error> {
        let parts = [
            (before, self.upload),
            (image.fresh, image.first),
            (true, image.draw),
            (after, self.after),
        ];
        let mut wanted = [vk::CommandBuffer::null(); 4];
        let mut count = 0;
        for (_, buffer) in parts.into_iter().filter(|part| part.0) {
            wanted[count] = buffer;
            count += 1;
        }
        let all = &wanted[..count];
        self.exported = None;
        let signal = self.signal.as_ref().filter(|_| image.shared);
        let Some(signal) = signal else {
            self.submit(all, &[])?;
            if let Some(waiter) = self.waiter.as_ref().filter(|_| image.shared) {
                // Without the thread the frame is simply waited for.
                self.watched = waiter.start().is_ok();
            }
            return Ok(());
        };
        self.submit(all, &[signal.semaphore])?;
        self.exported = signal.export()?;
        Ok(())
    }

    /// The fence of the last frame drawn into a shared image; `None` if it
    /// has none, and the frame is to be waited for.
    pub fn take_fence(&mut self) -> Option<OwnedFd> {
        self.exported.take()
    }

    /// Readable once the waiting thread is done with the last frame; `None`
    /// unless it waits for it.
    pub fn watched(&self) -> Option<BorrowedFd<'_>> {
        let waiter = self.waiter.as_ref().filter(|_| self.watched)?;
        Some(waiter.done())
    }

    /// Takes the waiting thread's word if it has given it, or waits at most
    /// `limit` nanoseconds for it: after that the fence is ours again. False
    /// while it is still the thread's.
    fn reclaim(&mut self, limit: u64) -> Result<bool, Error> {
        if !self.watched {
            return Ok(true);
        }
        let lost = Error::Call("waiting for the waiter", vk::Result::TIMEOUT);
        let Some(waiter) = &self.waiter else {
            return Err(lost);
        };
        if limit > 0 {
            let mut polled = PollSet::default();
            polled.watch(waiter.done(), false);
            let waited = polled.wait(Some(Duration::from_nanos(limit)));
            waited.map_err(|_| Error::Call("poll", vk::Result::ERROR_UNKNOWN))?;
        }
        match waiter.finished() {
            Ok(None) if limit == 0 => Ok(false),
            Ok(Some(true)) => {
                self.watched = false;
                Ok(true)
            }
            _ => Err(lost),
        }
    }

    /// Whether the last submission is done, without waiting.
    pub fn done(&mut self) -> Result<bool, Error> {
        if self.watched {
            return self.reclaim(0);
        }
        // SAFETY: our fence.
        call("vkGetFenceStatus", unsafe {
            self.device.get_fence_status(self.fence)
        })
    }

    /// Submits a copy of an image of our own into `into`.
    pub fn submit_copy(&mut self, image: &Image, into: &Buffer) -> Result<(), Error> {
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(extent(image.size));
        let visible = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ);
        // SAFETY: the idle `once`; an image of our own rests ready to be
        // copied from, and the buffer holds its pixels.
        unsafe {
            self.record(self.once, |cmd| {
                self.device.cmd_copy_image_to_buffer(
                    cmd,
                    image.raw,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    into.raw,
                    &[region],
                );
                self.device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::HOST,
                    vk::DependencyFlags::empty(),
                    &[visible],
                    &[],
                    &[],
                );
            })?;
        }
        self.submit(&[self.once], &[])
    }

    fn submit(
        &self,
        buffers: &[vk::CommandBuffer],
        signals: &[vk::Semaphore],
    ) -> Result<(), Error> {
        let submit = [vk::SubmitInfo::default()
            .command_buffers(buffers)
            .signal_semaphores(signals)];
        // SAFETY: recorded buffers of this queue's family, not in flight, and
        // an unsignalled fence.
        call("vkQueueSubmit", unsafe {
            self.device.queue_submit(self.queue, &submit, self.fence)
        })
    }

    #[cfg(feature = "hw")]
    pub fn spoil_next_wait(&mut self) {
        self.spoilt = true;
    }

    /// Waits for the last submission, at most `limit` nanoseconds.
    pub fn wait(&mut self, limit: u64) -> Result<(), Error> {
        if std::mem::take(&mut self.spoilt) {
            // The fence stays in use, as after a real timeout.
            return Err(Error::Call("vkWaitForFences", vk::Result::TIMEOUT));
        }
        if !self.reclaim(limit)? {
            return Err(Error::Call("waiting for the waiter", vk::Result::TIMEOUT));
        }
        let fences = [self.fence];
        // SAFETY: our fence, submitted with the work waited for.
        unsafe {
            call(
                "vkWaitForFences",
                self.device.wait_for_fences(&fences, true, limit),
            )?;
            call("vkResetFences", self.device.reset_fences(&fences))
        }
    }

    /// How long the last drawing took on the GPU, in nanoseconds. Only after
    /// its `wait`.
    pub fn drawing_ns(&self, device: &Device) -> Result<u64, Error> {
        let mut times = [0_u64; 2];
        // SAFETY: two queries, written by the finished submission.
        call("vkGetQueryPoolResults", unsafe {
            self.device.get_query_pool_results(
                self.times,
                0,
                &mut times,
                vk::QueryResultFlags::TYPE_64,
            )
        })?;
        let [start, end] = times;
        Ok(select::elapsed_ns(
            start,
            end,
            device.time_bits,
            device.tick,
        ))
    }
}

#[derive(Clone, Copy)]
enum Turn {
    First,
    ToDraw,
    ToRest,
}
