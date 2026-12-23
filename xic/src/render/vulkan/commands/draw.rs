//! What draws: each image's recorded draw with its change of layout, and the
//! rectangles of a part of a frame, as blur draws what lies under a picture.

use ash::vk;

use super::super::Error;
use super::super::buffer::Frame;
use super::super::image::{Image, colour_range, extent};
use super::super::pipeline::{self, Pipeline};
use super::Commands;

impl Commands {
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
        // What is not redrawn stays; cleared, it is clear all through.
        let load = match image.cleared {
            true => vk::AttachmentLoadOp::CLEAR,
            false => vk::AttachmentLoadOp::LOAD,
        };
        let colour = [vk::RenderingAttachmentInfo::default()
            .image_view(image.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(load)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let rendering = vk::RenderingInfo::default()
            .render_area(area)
            .layer_count(1)
            .color_attachments(&colour);
        // SAFETY: the caller's.
        unsafe {
            device.cmd_reset_query_pool(cmd, self.times, 0, 2);
            device.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.times, 0);
            self.turn(cmd, image, Turn::ToDraw);
            device.cmd_begin_rendering(cmd, &rendering);
            device.cmd_set_viewport(cmd, 0, &[viewport]);
            device.cmd_set_scissor(cmd, 0, &[area]);
            self.bind(cmd, [size[0], size[1], 0.0, 0.0], frame, pipeline, textures);
            device.cmd_draw_indirect(cmd, frame.indirect.raw, 0, 1, 0);
            device.cmd_end_rendering(cmd);
            self.turn(cmd, image, Turn::ToRest);
            let last = vk::PipelineStageFlags::BOTTOM_OF_PIPE;
            device.cmd_write_timestamp(cmd, last, self.times, 1);
        }
    }

    /// Draws `count` of the frame's rectangles from `first` on into the
    /// render pass begun, whose target shows the part `area` of the monitor.
    ///
    /// # Safety
    /// `cmd` must be recording a render pass of `area`'s size, and every
    /// handle belong to this device.
    pub unsafe fn draw_part(
        &self,
        cmd: vk::CommandBuffer,
        (area, first, count): (layout::Rect, u32, u32),
        frame: &Frame,
        pipeline: &Pipeline,
        textures: vk::DescriptorSet,
    ) {
        let place = [area.size.w, area.size.h, area.loc.x, area.loc.y];
        // SAFETY: the caller's.
        unsafe {
            self.bind(cmd, place.map(|v| v as f32), frame, pipeline, textures);
            self.device.cmd_draw(cmd, 6, count, 0, first);
        }
    }

    /// Binds what rectangles are drawn with, into a target of the size and
    /// place on the monitor given.
    ///
    /// # Safety
    /// As `draw_part`.
    unsafe fn bind(
        &self,
        cmd: vk::CommandBuffer,
        place: [f32; 4],
        frame: &Frame,
        pipeline: &Pipeline,
        textures: vk::DescriptorSet,
    ) {
        let device = &self.device;
        let mut bytes = [0; pipeline::SCREEN as usize];
        for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(place) {
            *chunk = value.to_ne_bytes();
        }
        // SAFETY: the caller's.
        unsafe {
            let graphics = vk::PipelineBindPoint::GRAPHICS;
            device.cmd_bind_pipeline(cmd, graphics, pipeline.raw);
            device.cmd_bind_descriptor_sets(cmd, graphics, pipeline.layout, 0, &[textures], &[]);
            device.cmd_bind_vertex_buffers(cmd, 0, &[frame.rectangles.raw], &[0]);
            device.cmd_push_constants(cmd, pipeline.layout, pipeline::STAGES, 0, &bytes);
        }
    }

    /// Moves an image between resting and being drawn. A shared one rests
    /// with the host: it is released to it and acquired back.
    ///
    /// # Safety
    /// `cmd` must be recording and `image` belong to this device.
    pub(super) unsafe fn turn(&self, cmd: vk::CommandBuffer, image: &Image, turn: Turn) {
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
            Turn::ToRest => (written, Access::TRANSFER_READ | Access::SHADER_READ),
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
}

#[derive(Clone, Copy)]
pub(super) enum Turn {
    First,
    ToDraw,
    ToRest,
}
