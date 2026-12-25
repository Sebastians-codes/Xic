//! A client's buffer copied as it is into another's by the GPU's copy engine:
//! a queue that does nothing else. A picture drawn between a game's own holds
//! those up for as long as the GPU takes to go from one program's drawing to
//! another's, many times what the drawing itself takes; a copy there does not.

use ash::vk;

use super::super::device::Device;
use super::super::image::{Image, colour_range, extent};
use super::super::{Error, call};
use super::Commands;

/// The copy engine's queue and the commands recorded for it.
pub(super) struct Mover {
    device: ash::Device,
    pub queue: vk::Queue,
    family: u32,
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
}

impl Drop for Mover {
    fn drop(&mut self) {
        // SAFETY: our own pool, and its buffer with it; whoever drops this has
        // waited for the device.
        unsafe { self.device.destroy_command_pool(self.pool, None) };
    }
}

impl Mover {
    /// `None` on a GPU with no engine for it.
    pub fn new(device: &Device) -> Result<Option<Self>, Error> {
        let Some((queue, family)) = device.copier else {
            return Ok(None);
        };
        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: a live device, and a family it has a queue of.
        let pool = unsafe { device.raw.create_command_pool(&info, None) };
        let mut mover = Mover {
            device: device.raw.clone(),
            queue,
            family,
            pool: call("vkCreateCommandPool", pool)?,
            commands: vk::CommandBuffer::null(),
        };
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(mover.pool)
            .command_buffer_count(1);
        // SAFETY: the pool just made.
        let made = unsafe { device.raw.allocate_command_buffers(&info) };
        mover.commands = call("vkAllocateCommandBuffers", made)?[0];
        Ok(Some(mover))
    }

    /// The change of hands of a buffer that rests with its client, to us or
    /// `back`; a `fresh` one holds nothing yet.
    fn hand(&self, image: vk::Image, access: vk::AccessFlags, back: bool, fresh: bool) {
        use vk::{ImageLayout as Layout, PipelineStageFlags as Stage};
        let (client, none) = (vk::QUEUE_FAMILY_FOREIGN_EXT, vk::AccessFlags::empty());
        let (from, to) = match (back, fresh) {
            (true, _) => (self.family, client),
            (false, true) => (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
            (false, false) => (client, self.family),
        };
        let (wrote, reads) = if back { (access, none) } else { (none, access) };
        let held = match !back && fresh {
            true => Layout::UNDEFINED,
            false => Layout::GENERAL,
        };
        let barrier = vk::ImageMemoryBarrier::default()
            .image(image)
            .subresource_range(colour_range())
            .old_layout(held)
            .new_layout(Layout::GENERAL)
            .src_queue_family_index(from)
            .dst_queue_family_index(to)
            .src_access_mask(wrote)
            .dst_access_mask(reads);
        let (all, flags) = (Stage::ALL_COMMANDS, vk::DependencyFlags::empty());
        // SAFETY: only called while the commands are being recorded, with an
        // image of this device.
        unsafe {
            self.device
                .cmd_pipeline_barrier(self.commands, all, all, flags, &[], &[], &[barrier]);
        }
    }

    /// Copies all of `from`, a client's of the same size and format, into
    /// `to`.
    fn copy(&self, from: vk::Image, to: &Image) {
        let (read, written) = (
            vk::AccessFlags::TRANSFER_READ,
            vk::AccessFlags::TRANSFER_WRITE,
        );
        self.hand(from, read, false, false);
        self.hand(to.raw, written, false, to.fresh);
        let whole = vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .layer_count(1);
        let region = vk::ImageCopy::default()
            .src_subresource(whole)
            .dst_subresource(whole)
            .extent(extent(to.size));
        let general = vk::ImageLayout::GENERAL;
        // SAFETY: as in `hand`; both were made to be copied from and into.
        unsafe {
            self.device
                .cmd_copy_image(self.commands, from, general, to.raw, general, &[region]);
        }
        self.hand(from, read, true, false);
        self.hand(to.raw, written, true, false);
    }
}

impl Commands {
    /// Whether there is an engine for [`Commands::submit_moved`].
    pub fn moves(&self) -> bool {
        self.mover.is_some()
    }

    /// Submits a copy of a client's buffer into the shared image `to`, told
    /// of as a frame is. Nothing may be in flight.
    pub fn submit_moved(&mut self, from: vk::Image, to: &Image) -> Result<(), Error> {
        let Some(mover) = &self.mover else {
            return Err(Error::NoFrame);
        };
        let (queue, commands) = (mover.queue, mover.commands);
        // SAFETY: the engine's own idle buffer; both images are this device's
        // and stay until the submission is done.
        unsafe { self.record(commands, |_| mover.copy(from, to)) }?;
        self.timed = false;
        self.send(queue, &[commands], true)
    }
}
