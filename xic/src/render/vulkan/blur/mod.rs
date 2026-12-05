//! Blurred pictures: which a frame makes anew (`render::blur` says), and the
//! passes that make them, dual-Kawase: what lies under an area is drawn,
//! halved a few times and doubled back up. The pictures are kept in the
//! textures' last places, where the backdrop pieces sample them. A frame in
//! which nothing under a backdrop changed records nothing.

mod pipeline;
pub mod plan;
mod target;

use ash::vk;
use layout::Size;

use super::Error;
use super::buffer::Frame;
use super::cache::{BLURRED, SLOTS};
use super::commands::Commands;
use super::device::Device;
use super::image::colour_range;
use super::pipeline::Pipeline;
use super::textures::Textures;
use crate::render::blur::{Blurs, Work, backdrops};
use crate::render::scene::{Backdrop, Scene, SurfaceKey};

use pipeline::BlurPipeline;
use plan::{DOWN, LAST, Places, UP};
use target::Target;

/// The most halvings.
const MOST_PASSES: usize = 6;

struct Picture {
    /// The monitor it is a picture on.
    monitor: u32,
    key: SurfaceKey,
    slot: u32,
    /// As large as what shows of the area.
    target: Target,
}

/// The pictures blurred from and through: level 0 holds what lies under, each
/// further one half the one before.
#[derive(Default)]
struct Scratch {
    size: Size,
    levels: Vec<Target>,
    sets: Vec<vk::DescriptorSet>,
}

/// Where the rectangles that draw what lies under one picture are among a
/// frame's.
#[derive(Clone, Copy, Debug, Default)]
pub struct Under {
    pub first: u32,
    pub count: u32,
}

pub struct Blurring {
    device: ash::Device,
    // In the order they must be destroyed: what uses the pipeline first.
    pictures: Vec<Picture>,
    scratch: Scratch,
    pipeline: BlurPipeline,
    /// What each monitor's pictures were made from, and the one being drawn.
    planned: Vec<(u32, Blurs)>,
    monitor: u32,
    /// This frame's, bottom first; reused, as is `under`.
    pub work: Vec<Work>,
    pub under: Vec<Under>,
    /// Pictures made since the renderer was.
    pub made: u64,
}

impl Blurring {
    pub fn new(device: &Device, cache: vk::PipelineCache) -> Result<Self, Error> {
        Ok(Blurring {
            device: device.raw.clone(),
            pictures: Vec::new(),
            scratch: Scratch::default(),
            pipeline: BlurPipeline::new(&device.raw, cache)?,
            planned: Vec::new(),
            monitor: 0,
            work: Vec::new(),
            under: Vec::new(),
            made: 0,
        })
    }

    /// Drops every picture. Nothing may be in flight.
    pub fn forget(&mut self) {
        self.planned.clear();
        self.pictures.clear();
        self.scratch = Scratch::default();
    }

    /// Drops the pictures of a monitor that shows nothing any more. Nothing
    /// may be in flight.
    pub fn leave(&mut self, monitor: u32) {
        self.planned.retain(|p| p.0 != monitor);
        self.pictures.retain(|p| p.monitor != monitor);
    }

    /// The picture of a surface's backdrop on the monitor being drawn.
    fn picture(&self, key: SurfaceKey) -> Option<usize> {
        let monitor = self.monitor;
        let ours = |p: &Picture| p.monitor == monitor && p.key == key;
        self.pictures.iter().position(ours)
    }

    /// The place of the textures that holds a surface's picture.
    pub fn slot(&self, key: SurfaceKey) -> Option<u32> {
        self.picture(key).map(|at| self.pictures[at].slot)
    }

    /// Works out what `scene`, a frame of monitor `monitor`, needs made, and
    /// has the pictures to make it in. Nothing may be in flight.
    pub fn plan(
        &mut self,
        device: &Device,
        textures: &Textures,
        monitor: u32,
        scene: &Scene,
    ) -> Result<(), Error> {
        self.monitor = monitor;
        let shown = |key| backdrops(scene).any(|(_, b)| b.key == key);
        self.pictures
            .retain(|p| p.monitor != monitor || shown(p.key));
        let at = self.planned.iter().position(|p| p.0 == monitor);
        let at = at.unwrap_or_else(|| {
            self.planned.push((monitor, Blurs::default()));
            self.planned.len() - 1
        });
        let pictures = &self.pictures;
        let held = |of: Backdrop| {
            let size = plan::places(of, scene.size).shown.size;
            let ours = |p: &&Picture| p.monitor == monitor && p.key == of.key;
            let found = pictures.iter().find(ours);
            found.is_some_and(|p| p.target.size == size)
        };
        self.planned[at].1.plan(scene, held, &mut self.work);
        let mut index = 0;
        while let Some(&work) = self.work.get(index) {
            if self.room_for(device, textures, work.backdrop, scene.size)? {
                index += 1;
            } else {
                self.work.remove(index);
            }
        }
        if self.work.is_empty() {
            return Ok(());
        }
        self.scratch_for(device, scene.size)
    }

    /// A picture for a backdrop; false if it needs none, or there is no place
    /// left, and it stays unblurred.
    fn room_for(
        &mut self,
        device: &Device,
        textures: &Textures,
        of: Backdrop,
        screen: Size,
    ) -> Result<bool, Error> {
        let size = plan::places(of, screen).shown.size;
        let found = self.picture(of.key);
        if size.w <= 0 || size.h <= 0 {
            if let Some(at) = found {
                self.pictures.swap_remove(at);
            }
            return Ok(false);
        }
        if found.is_some_and(|at| self.pictures[at].target.size == size) {
            return Ok(true);
        }
        if let Some(at) = found {
            self.pictures.swap_remove(at);
        }
        let taken = |slot: &u32| self.pictures.iter().any(|p| p.slot == *slot);
        let Some(slot) = (SLOTS - BLURRED..SLOTS).find(|s| !taken(s)) else {
            return Ok(false);
        };
        let target = Target::new(device, size)?;
        textures.lend(slot, target.view);
        self.pictures.push(Picture {
            monitor: self.monitor,
            key: of.key,
            slot,
            target,
        });
        Ok(true)
    }

    /// Scratch pictures large enough for all of this frame's work.
    fn scratch_for(&mut self, device: &Device, screen: Size) -> Result<(), Error> {
        let mut size = self.scratch.size;
        let mut levels = self.scratch.levels.len();
        for work in &self.work {
            let under = plan::places(work.backdrop, screen).under.size;
            size = Size {
                w: size.w.max(under.w),
                h: size.h.max(under.h),
            };
            levels = levels.max(passes(work.backdrop) + 1);
        }
        if size == self.scratch.size && levels == self.scratch.levels.len() {
            return Ok(());
        }
        self.scratch = Scratch::default();
        for level in 0..levels as u32 {
            let target = Target::new(device, plan::halved(size, level))?;
            self.scratch.levels.push(target);
        }
        let views: Vec<_> = self.scratch.levels.iter().map(|t| t.view).collect();
        self.scratch.sets = self.pipeline.sets(&views)?;
        self.scratch.size = size;
        Ok(())
    }

    /// Records this frame's work into the commands' blur buffer, drawing
    /// what lies under each picture from the frame's rectangles. Nothing may
    /// be in flight, and what the scene samples must be made ready by what is
    /// submitted ahead of it.
    pub fn record(
        &mut self,
        commands: &Commands,
        screen: Size,
        frame: &Frame,
        (pipeline, textures): (&Pipeline, vk::DescriptorSet),
    ) -> Result<(), Error> {
        let drawn = (commands, frame, pipeline, textures);
        // SAFETY: the caller keeps nothing in flight, and every handle is the
        // device's that the commands are.
        unsafe { commands.record_blur(|cmd| self.every(cmd, screen, drawn)) }
    }

    /// # Safety
    /// `cmd` must be recording, with everything the scene samples ready to be
    /// sampled.
    unsafe fn every(
        &mut self,
        cmd: vk::CommandBuffer,
        screen: Size,
        (commands, frame, pipeline, textures): (&Commands, &Frame, &Pipeline, vk::DescriptorSet),
    ) {
        let device = &self.device.clone();
        for (work, &under) in self.work.iter().zip(&self.under) {
            let places = plan::places(work.backdrop, screen);
            let Some(at) = self.picture(work.backdrop.key) else {
                continue;
            };
            let picture = &self.pictures[at];
            let level0 = &self.scratch.levels[0];
            // SAFETY: the caller's; the scratch pictures hold this work.
            unsafe {
                into(device, cmd, level0, places.under.size, || {
                    let part = (places.under, under.first, under.count);
                    commands.draw_part(cmd, part, frame, pipeline, textures);
                });
                self.passes(device, cmd, work.backdrop, places, picture);
            }
            self.made += 1;
        }
    }

    /// # Safety
    /// As `record`, with level 0 holding what lies under.
    unsafe fn passes(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        of: Backdrop,
        places: Places,
        picture: &Picture,
    ) {
        let (under, offset) = (places.under.size, of.blur.offset);
        let count = passes(of);
        let level = |n: usize| (&self.scratch.levels[n], plan::halved(under, n as u32));
        let ratio = |a: Size, b: Size| (a.w as f32 / b.w as f32, a.h as f32 / b.h as f32);
        let step = |from: usize, to: usize, kind: u32| {
            let ((source, used), (target, size)) = (level(from), level(to));
            let how = plan::constants(kind, (used, source.size), ratio(used, size), (0, 0), offset);
            // SAFETY: the caller's.
            unsafe { self.pass(device, cmd, from, (target, size), how) };
        };
        (0..count).for_each(|n| step(n, n + 1, DOWN));
        (1..count).rev().for_each(|n| step(n + 1, n, UP));
        // The last step up is into the picture itself: its pixels are those of
        // level 0 from where the area begins.
        let (source, used) = level(1);
        let from = (
            places.shown.loc.x - places.under.loc.x,
            places.shown.loc.y - places.under.loc.y,
        );
        let how = plan::constants(LAST, (used, source.size), ratio(used, under), from, offset);
        let size = places.shown.size;
        // SAFETY: the caller's.
        unsafe { self.pass(device, cmd, 1, (&picture.target, size), how) };
    }

    /// # Safety
    /// As `record`, with the source level ready to be sampled.
    unsafe fn pass(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        source: usize,
        (target, size): (&Target, Size),
        constants: [u32; 13],
    ) {
        let mut bytes = [0; pipeline::PASS as usize];
        for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(constants) {
            *chunk = word.to_ne_bytes();
        }
        let (layout, graphics) = (self.pipeline.layout, vk::PipelineBindPoint::GRAPHICS);
        let set = [self.scratch.sets[source]];
        // SAFETY: the caller's.
        unsafe {
            into(device, cmd, target, size, || {
                device.cmd_bind_pipeline(cmd, graphics, self.pipeline.raw);
                device.cmd_bind_descriptor_sets(cmd, graphics, layout, 0, &set, &[]);
                let stage = vk::ShaderStageFlags::FRAGMENT;
                device.cmd_push_constants(cmd, layout, stage, 0, &bytes);
                device.cmd_draw(cmd, 3, 1, 0, 0);
            });
        }
    }
}

fn passes(of: Backdrop) -> usize {
    of.blur.passes.clamp(1, MOST_PASSES as i32) as usize
}

/// Records a render pass into the first `size` pixels of `target`, whose
/// content before is given up, and leaves it ready to be sampled.
///
/// # Safety
/// `cmd` must be recording and `target` belong to `device`.
unsafe fn into(
    device: &ash::Device,
    cmd: vk::CommandBuffer,
    target: &Target,
    size: Size,
    fill: impl FnOnce(),
) {
    use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};
    let area = vk::Rect2D::default().extent(vk::Extent2D {
        width: size.w.max(1) as u32,
        height: size.h.max(1) as u32,
    });
    let viewport = vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: size.w.max(1) as f32,
        height: size.h.max(1) as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    };
    let colour = [vk::RenderingAttachmentInfo::default()
        .image_view(target.view)
        .image_layout(Layout::COLOR_ATTACHMENT_OPTIMAL)
        .load_op(vk::AttachmentLoadOp::DONT_CARE)
        .store_op(vk::AttachmentStoreOp::STORE)];
    let rendering = vk::RenderingInfo::default()
        .render_area(area)
        .layer_count(1)
        .color_attachments(&colour);
    let turn = |from, to, wrote, reads, after, before| {
        let barrier = vk::ImageMemoryBarrier::default()
            .old_layout(from)
            .new_layout(to)
            .src_access_mask(wrote)
            .dst_access_mask(reads)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(target.raw)
            .subresource_range(colour_range());
        // SAFETY: the caller's.
        unsafe {
            let none = vk::DependencyFlags::empty();
            device.cmd_pipeline_barrier(cmd, after, before, none, &[], &[], &[barrier]);
        }
    };
    turn(
        Layout::UNDEFINED,
        Layout::COLOR_ATTACHMENT_OPTIMAL,
        Access::empty(),
        Access::COLOR_ATTACHMENT_WRITE,
        // Whoever sampled it last, in this frame or the one before, is done.
        Stage::FRAGMENT_SHADER,
        Stage::COLOR_ATTACHMENT_OUTPUT,
    );
    // SAFETY: the caller's; the area lies within the target.
    unsafe {
        device.cmd_begin_rendering(cmd, &rendering);
        device.cmd_set_viewport(cmd, 0, &[viewport]);
        device.cmd_set_scissor(cmd, 0, &[area]);
        fill();
        device.cmd_end_rendering(cmd);
    }
    turn(
        Layout::COLOR_ATTACHMENT_OPTIMAL,
        Layout::SHADER_READ_ONLY_OPTIMAL,
        Access::COLOR_ATTACHMENT_WRITE,
        Access::SHADER_READ,
        Stage::COLOR_ATTACHMENT_OUTPUT,
        Stage::FRAGMENT_SHADER,
    );
}
