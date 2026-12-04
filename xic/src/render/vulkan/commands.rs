//! The command buffers, recorded once for a target and submitted again for
//! every frame: one draws, one copies the picture out. With them the fence
//! that says a submission is done and the two timestamps around the drawing.

use ash::vk;

use super::device::Device;
use super::pipeline::Pipeline;
use super::target::{Target, colour_range};
use super::{Error, call, select};

pub struct Commands {
    device: ash::Device,
    queue: vk::Queue,
    pool: vk::CommandPool,
    draw: vk::CommandBuffer,
    copy: vk::CommandBuffer,
    fence: vk::Fence,
    times: vk::QueryPool,
}

impl Drop for Commands {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored). Destroying the pool
        // frees its buffers.
        unsafe {
            let _ = self.device.device_wait_idle();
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
            pool: vk::CommandPool::null(),
            draw: vk::CommandBuffer::null(),
            copy: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            times: vk::QueryPool::null(),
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
                .command_buffer_count(2);
            let buffers = call(
                "vkAllocateCommandBuffers",
                raw.allocate_command_buffers(&buffers),
            )?;
            (commands.draw, commands.copy) = (buffers[0], buffers[1]);
            let fence = vk::FenceCreateInfo::default();
            commands.fence = call("vkCreateFence", raw.create_fence(&fence, None))?;
            commands.times = call("vkCreateQueryPool", raw.create_query_pool(&times, None))?;
        }
        Ok(commands)
    }

    /// Records both buffers for `target`. Nothing may be in flight.
    pub fn record(&mut self, target: &Target, pipeline: &Pipeline) -> Result<(), Error> {
        let begin = vk::CommandBufferBeginInfo::default();
        // SAFETY: our buffers, not in flight; the target and pipeline outlive
        // every submission of the recording.
        unsafe {
            call(
                "vkBeginCommandBuffer",
                self.device.begin_command_buffer(self.draw, &begin),
            )?;
            self.record_draw(target, pipeline);
            call(
                "vkEndCommandBuffer",
                self.device.end_command_buffer(self.draw),
            )?;
            call(
                "vkBeginCommandBuffer",
                self.device.begin_command_buffer(self.copy, &begin),
            )?;
            self.record_copy(target);
            call(
                "vkEndCommandBuffer",
                self.device.end_command_buffer(self.copy),
            )
        }
    }

    /// # Safety
    /// `self.draw` must be recording.
    unsafe fn record_draw(&self, target: &Target, pipeline: &Pipeline) {
        let (device, cmd) = (&self.device, self.draw);
        let size = [target.size.w.max(1) as f32, target.size.h.max(1) as f32];
        let area = vk::Rect2D::default().extent(vk::Extent2D {
            width: target.size.w.max(1) as u32,
            height: target.size.h.max(1) as u32,
        });
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: size[0],
            height: size[1],
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let colour = [vk::RenderingAttachmentInfo::default()
            .image_view(target.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let rendering = vk::RenderingInfo::default()
            .render_area(area)
            .layer_count(1)
            .color_attachments(&colour);
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&size[0].to_ne_bytes());
        bytes[4..].copy_from_slice(&size[1].to_ne_bytes());
        // SAFETY: the caller's, and every handle belongs to this device.
        unsafe {
            device.cmd_reset_query_pool(cmd, self.times, 0, 2);
            device.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.times, 0);
            self.turn(cmd, target.image, Turn::ToDraw);
            device.cmd_begin_rendering(cmd, &rendering);
            device.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline.raw);
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[area]);
            device.cmd_bind_vertex_buffers(cmd, 0, &[target.rectangles.raw], &[0]);
            let stage = vk::ShaderStageFlags::VERTEX;
            device.cmd_push_constants(cmd, pipeline.layout, stage, 0, &bytes);
            device.cmd_draw_indirect(cmd, target.indirect.raw, 0, 1, 0);
            device.cmd_end_rendering(cmd);
            self.turn(cmd, target.image, Turn::ToRead);
            let last = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
            device.cmd_write_timestamp(cmd, last, self.times, 1);
        }
    }

    /// # Safety
    /// `self.copy` must be recording.
    unsafe fn record_copy(&self, target: &Target) {
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_extent(vk::Extent3D {
                width: target.size.w.max(1) as u32,
                height: target.size.h.max(1) as u32,
                depth: 1,
            });
        let visible = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ);
        // SAFETY: the caller's; the image is left ready to be copied from by
        // the draw submitted before.
        unsafe {
            self.device.cmd_copy_image_to_buffer(
                self.copy,
                target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                target.readback.raw,
                &[region],
            );
            self.device.cmd_pipeline_barrier(
                self.copy,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &[visible],
                &[],
                &[],
            );
        }
    }

    /// # Safety
    /// `cmd` must be recording and `image` belong to this device.
    unsafe fn turn(&self, cmd: vk::CommandBuffer, image: vk::Image, turn: Turn) {
        use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};
        let (from, to, before, after, wrote, reads) = match turn {
            Turn::ToDraw => (
                Layout::UNDEFINED,
                Layout::COLOR_ATTACHMENT_OPTIMAL,
                Stage::COLOR_ATTACHMENT_OUTPUT,
                Stage::COLOR_ATTACHMENT_OUTPUT,
                Access::empty(),
                Access::COLOR_ATTACHMENT_WRITE,
            ),
            Turn::ToRead => (
                Layout::COLOR_ATTACHMENT_OPTIMAL,
                Layout::TRANSFER_SRC_OPTIMAL,
                Stage::COLOR_ATTACHMENT_OUTPUT,
                Stage::TRANSFER,
                Access::COLOR_ATTACHMENT_WRITE,
                Access::TRANSFER_READ,
            ),
        };
        let barrier = vk::ImageMemoryBarrier::default()
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(wrote)
            .dst_access_mask(reads)
            .image(image)
            .subresource_range(colour_range());
        // SAFETY: the caller's.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                before,
                after,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
    }

    pub fn submit_draw(&mut self) -> Result<(), Error> {
        self.submit(self.draw)
    }

    pub fn submit_copy(&mut self) -> Result<(), Error> {
        self.submit(self.copy)
    }

    fn submit(&self, cmd: vk::CommandBuffer) -> Result<(), Error> {
        let buffers = [cmd];
        let submit = [vk::SubmitInfo::default().command_buffers(&buffers)];
        // SAFETY: a recorded buffer of this queue's family, not in flight, and
        // an unsignalled fence.
        call("vkQueueSubmit", unsafe {
            self.device.queue_submit(self.queue, &submit, self.fence)
        })
    }

    /// Waits for the last submission, at most `limit` nanoseconds.
    pub fn wait(&mut self, limit: u64) -> Result<(), Error> {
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
    ToDraw,
    ToRead,
}
