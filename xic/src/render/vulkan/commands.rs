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
use super::image::{Image, extent};
use super::pipeline::Pipeline;
use super::signal::Signal;
use super::{Error, call, select};
use crate::backend::poll::PollSet;
use crate::backend::waiter::Waiter;

mod draw;
mod moved;

use draw::Turn;
use moved::Mover;

/// Two timestamps around the draw, two around the blur.
const QUERIES: u32 = 4;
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
    /// Recorded for each frame that has blurred pictures to make: after the
    /// copies, before the draw.
    pub blur: vk::CommandBuffer,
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
    /// The last frame made blurred pictures, and timed that.
    blurred: bool,
    /// The last submission timed what it drew: a copy does not.
    timed: bool,
    /// What copies clients' buffers, where the GPU has an engine for it.
    mover: Option<Mover>,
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
            self.mover = None;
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
            blur: vk::CommandBuffer::null(),
            after: vk::CommandBuffer::null(),
            once: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            times: vk::QueryPool::null(),
            signal: Signal::new(device),
            exported: None,
            waiter: None,
            watched: false,
            spoilt: false,
            blurred: false,
            timed: false,
            mover: None,
        };
        commands.mover = Mover::new(device)?;
        let pool = vk::CommandPoolCreateInfo::default()
            .queue_family_index(device.family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let times = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(QUERIES);
        // SAFETY: a live device; the infos live across the calls.
        unsafe {
            let raw = &device.raw;
            commands.pool = call("vkCreateCommandPool", raw.create_command_pool(&pool, None))?;
            let buffers = vk::CommandBufferAllocateInfo::default()
                .command_pool(commands.pool)
                .command_buffer_count(4);
            let buffers = call(
                "vkAllocateCommandBuffers",
                raw.allocate_command_buffers(&buffers),
            )?;
            (commands.upload, commands.once) = (buffers[0], buffers[1]);
            (commands.after, commands.blur) = (buffers[2], buffers[3]);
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
    pub(super) unsafe fn record(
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

    /// Records into the blur buffer what `fill` adds, timed.
    ///
    /// # Safety
    /// Nothing may be in flight, and `fill` must record valid commands.
    pub unsafe fn record_blur(&self, fill: impl FnOnce(vk::CommandBuffer)) -> Result<(), Error> {
        // SAFETY: the caller's; queries 2 and 3 are this buffer's alone.
        unsafe {
            self.record(self.blur, |cmd| {
                let device = &self.device;
                device.cmd_reset_query_pool(cmd, self.times, 2, 2);
                let first = vk::PipelineStageFlags::TOP_OF_PIPE;
                device.cmd_write_timestamp(cmd, first, self.times, 2);
                fill(cmd);
                let last = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
                device.cmd_write_timestamp(cmd, last, self.times, 3);
            })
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

    /// Submits a frame: the image's draw, with what was recorded before and
    /// after it. `aside` marks a picture no monitor is shown: it is fenced
    /// whatever its image, and `Some(true)` copies it out as recorded with
    /// [`Commands::record_copy`].
    pub fn submit_frame(
        &mut self,
        image: &Image,
        [before, blur, after]: [bool; 3],
        aside: Option<bool>,
    ) -> Result<(), Error> {
        self.blurred = blur;
        let parts = [
            (before, self.upload),
            (blur, self.blur),
            (image.fresh, image.first),
            (true, image.draw),
            (after, self.after),
            (aside == Some(true), self.once),
        ];
        let mut wanted = [vk::CommandBuffer::null(); 6];
        let mut count = 0;
        for (_, buffer) in parts.into_iter().filter(|part| part.0) {
            wanted[count] = buffer;
            count += 1;
        }
        let all = &wanted[..count];
        self.timed = true;
        self.send(self.queue, all, image.shared || aside.is_some())
    }

    /// Submits `all` to `queue`, `fenced` for others to hear of its end.
    fn send(
        &mut self,
        queue: vk::Queue,
        all: &[vk::CommandBuffer],
        fenced: bool,
    ) -> Result<(), Error> {
        self.exported = None;
        let signal = self.signal.as_ref().filter(|_| fenced);
        let Some(signal) = signal else {
            self.submit(queue, all, &[])?;
            if let Some(waiter) = self.waiter.as_ref().filter(|_| fenced) {
                // Without the thread the frame is simply waited for.
                self.watched = waiter.start().is_ok();
            }
            return Ok(());
        };
        self.submit(queue, all, &[signal.semaphore])?;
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
        self.record_copy(image, into)?;
        self.submit(self.queue, &[self.once], &[])
    }

    /// Records a copy of an image of our own, resting after its draw, into
    /// `into`. Nothing may be in flight.
    pub fn record_copy(&mut self, image: &Image, into: &Buffer) -> Result<(), Error> {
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
            })
        }
    }

    fn submit(
        &self,
        queue: vk::Queue,
        buffers: &[vk::CommandBuffer],
        signals: &[vk::Semaphore],
    ) -> Result<(), Error> {
        let submit = [vk::SubmitInfo::default()
            .command_buffers(buffers)
            .signal_semaphores(signals)];
        // SAFETY: recorded buffers of this queue's family, not in flight, and
        // an unsignalled fence.
        call("vkQueueSubmit", unsafe {
            self.device.queue_submit(queue, &submit, self.fence)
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

    /// How long the last drawing took on the GPU, in nanoseconds; none for a
    /// copy. Only after its `wait`.
    pub fn drawing_ns(&self, device: &Device) -> Result<u64, Error> {
        if !self.timed {
            return Ok(0);
        }
        let drawn = self.elapsed(device, 0)?;
        let blur = match self.blurred {
            true => self.elapsed(device, 2)?,
            false => 0,
        };
        Ok(drawn + blur)
    }

    /// Between the two timestamps from query `first` on.
    fn elapsed(&self, device: &Device, first: u32) -> Result<u64, Error> {
        let mut times = [0_u64; 2];
        // SAFETY: two queries, written by the finished submission.
        call("vkGetQueryPoolResults", unsafe {
            self.device.get_query_pool_results(
                self.times,
                first,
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
