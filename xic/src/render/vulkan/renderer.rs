//! The renderer as the rest of xic uses it. It draws offscreen, to be read
//! back, or into images shared with the host. A frame copies what clients
//! changed into their textures, writes the rectangles of the areas to redraw
//! and submits the recorded commands; nothing is allocated unless something
//! new appeared.

use std::time::Duration;

use ash::vk;
use layout::{Rect, Size};

use super::Error;
use super::buffer::{Buffer, CAPACITY, Frame};
use super::cache::{Cache, Limits, Upload};
use super::commands::Commands;
use super::device::Device;
use super::export::{self, Export};
use super::image::Image;
use super::instances;
use super::pipeline::Pipeline;
use super::textures::Textures;
use crate::backend::drm_node::DrmNode;
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;

/// A frame that takes longer than this is a broken GPU.
const LIMIT: u64 = Duration::from_secs(2).as_nanos() as u64;

pub struct Renderer {
    // In the order they must be destroyed: the device last.
    images: Vec<Image>,
    readback: Option<Buffer>,
    frame: Frame,
    pipeline: Pipeline,
    textures: Textures,
    commands: Commands,
    device: Device,
    cache: Cache,
    /// Reused for every frame.
    uploads: Vec<Upload>,
    dropped: Vec<u32>,
    refused: Vec<u32>,
    /// A submitted frame has not been waited for.
    drawing: bool,
    /// A submission or its wait failed: the fence may still be in use, so
    /// nothing more may be submitted.
    broken: bool,
    /// In nanoseconds.
    limit: u64,
}

impl Renderer {
    /// On the GPU owning `wanted`, or the only one.
    pub fn new(wanted: Option<DrmNode>) -> Result<Self, Error> {
        let device = Device::open(wanted)?;
        let mut limits = Limits::default();
        limits.side = limits.side.min(device.largest_side);
        let textures = Textures::new(&device)?;
        let pipeline = Pipeline::new(&device.raw, textures.layout)?;
        Ok(Renderer {
            images: Vec::new(),
            readback: None,
            frame: Frame::new(&device)?,
            pipeline,
            textures,
            commands: Commands::new(&device)?,
            device,
            cache: Cache::new(limits),
            uploads: Vec::new(),
            dropped: Vec::new(),
            refused: Vec::new(),
            drawing: false,
            broken: false,
            limit: LIMIT,
        })
    }

    /// Shortens how long a frame may take, so a test can run into it.
    pub fn limit_wait(&mut self, limit: Duration) {
        self.limit = u64::try_from(limit.as_nanos()).unwrap_or(u64::MAX);
    }

    /// The GPU's name and queue priority, for logs.
    pub fn description(&self) -> String {
        let priority = match self.device.high_priority {
            true => "high priority queue",
            false => "default priority queue",
        };
        let node = self.device.gpu.render;
        let node = node.map_or_else(|| "unknown".to_owned(), |n| n.to_string());
        format!("{} (render node {node}), {priority}", self.device.gpu.name)
    }

    /// The format modifiers images can be shared in; none if the GPU cannot
    /// share them.
    pub fn modifiers(&self) -> Vec<u64> {
        match self.device.gpu.export {
            true => export::modifiers(&self.device)
                .into_iter()
                .map(|(modifier, _)| modifier)
                .collect(),
            false => Vec::new(),
        }
    }

    /// Forgets all images, to make new ones of another size or kind.
    pub fn reset(&mut self) -> Result<(), Error> {
        self.finish()?;
        self.images.clear();
        self.readback = None;
        Ok(())
    }

    /// Adds an image of `size` shared as a dmabuf in one of `modifiers`; it
    /// is drawn with its index, counted from 0 since the last `reset`.
    pub fn share(&mut self, size: Size, modifiers: &[u64]) -> Result<Export, Error> {
        self.finish()?;
        let (image, export) = Image::shared(&self.device, self.commands.pool, size, modifiers)?;
        self.add(image)?;
        Ok(export)
    }

    fn add(&mut self, image: Image) -> Result<(), Error> {
        let prepared =
            self.commands
                .prepare(&image, &self.frame, &self.pipeline, self.textures.set);
        self.images.push(image);
        self.checked(prepared)?;
        let waited = self.commands.wait(self.limit);
        self.checked(waited)
    }

    /// Starts drawing the whole `scene` offscreen; it does not wait for the
    /// GPU.
    pub fn draw(&mut self, scene: &Scene, pixels: &mut impl Pixels) -> Result<(), Error> {
        self.finish()?;
        let fits = |i: &Image| !i.shared && i.size == scene.size;
        if !self.images.first().is_some_and(fits) {
            self.reset()?;
            let image = Image::offscreen(&self.device, self.commands.pool, scene.size)?;
            self.add(image)?;
        }
        let whole = [Rect::new(0, 0, scene.size.w, scene.size.h)];
        self.draw_image(0, scene, &whole, pixels)
    }

    /// Starts drawing the `areas` of `scene` into an image; the rest of it
    /// stays as it was.
    pub fn draw_image(
        &mut self,
        index: usize,
        scene: &Scene,
        areas: &[Rect],
        pixels: &mut impl Pixels,
    ) -> Result<(), Error> {
        self.finish()?;
        if index >= self.images.len() {
            return Err(Error::NoFrame);
        }
        self.uploads.clear();
        self.dropped.clear();
        self.cache.plan(
            scene,
            |key| pixels.image(key),
            &mut self.uploads,
            &mut self.dropped,
        );
        self.dropped.iter().for_each(|&s| self.textures.discard(s));
        self.refused.clear();
        let uploaded = self.textures.upload(
            &self.device,
            self.commands.upload,
            &self.uploads,
            pixels,
            &mut self.refused,
        );
        let uploaded = uploaded.inspect_err(|_| self.cache.clear())?;
        self.refused
            .iter()
            .for_each(|&slot| self.cache.refuse(slot));
        self.write(scene, areas)?;
        let submitted = self.commands.submit_frame(&self.images[index], uploaded);
        self.checked(submitted)?;
        self.drawing = true;
        Ok(())
    }

    /// Writes the rectangles of the frame.
    fn write(&mut self, scene: &Scene, areas: &[Rect]) -> Result<(), Error> {
        let (cache, frame) = (&self.cache, &mut self.frame);
        let mut count = 0;
        instances::each(
            scene,
            areas,
            |key| cache.texture(key),
            |instance| {
                if count < CAPACITY {
                    frame.put(count, instance);
                }
                count += 1;
            },
        );
        if count > CAPACITY {
            return Err(Error::TooMuch);
        }
        frame.count(count as u32);
        Ok(())
    }

    fn usable(&self) -> Result<(), Error> {
        match self.broken {
            true => Err(Error::Broken),
            false => Ok(()),
        }
    }

    /// Gives the renderer up when submitting or waiting failed.
    fn checked(&mut self, result: Result<(), Error>) -> Result<(), Error> {
        self.broken |= result.is_err();
        result
    }

    /// Waits for the frame being drawn, if any, and returns what drawing it
    /// took on the GPU.
    pub fn finish(&mut self) -> Result<Option<Duration>, Error> {
        self.usable()?;
        if !self.drawing {
            return Ok(None);
        }
        self.drawing = false;
        let waited = self.commands.wait(self.limit);
        self.checked(waited)?;
        self.textures.trim();
        let ns = self.commands.drawing_ns(&self.device)?;
        Ok(Some(Duration::from_nanos(ns)))
    }

    /// The pixels of the last offscreen frame, `0xAARRGGBB`.
    pub fn read_back(&mut self, pixels: &mut Vec<u32>) -> Result<(), Error> {
        self.finish()?;
        let image = self.images.first().filter(|i| !i.shared);
        let Some(image) = image else {
            return Err(Error::NoFrame);
        };
        let length = image.size.w.max(1) as usize * image.size.h.max(1) as usize;
        if self.readback.as_ref().is_none_or(|b| b.words != length) {
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            self.readback = Some(Buffer::new(&self.device, length, usage)?);
        }
        let Some(buffer) = &mut self.readback else {
            return Err(Error::NoFrame);
        };
        let submitted = self.commands.submit_copy(image, buffer);
        self.broken |= submitted.is_err();
        submitted?;
        let waited = self.commands.wait(self.limit);
        self.broken |= waited.is_err();
        waited?;
        pixels.clear();
        pixels.extend_from_slice(buffer.words());
        Ok(())
    }
}
