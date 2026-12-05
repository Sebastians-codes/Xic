//! The renderer as the rest of xic uses it. It draws offscreen, to be read
//! back, or into images shared with the host. A frame copies what clients
//! changed into their textures, writes the rectangles of the areas to redraw
//! and submits the recorded commands; nothing is allocated unless something
//! new appeared.

use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::Duration;

use ash::vk;
use layout::{Rect, Size};

use super::Error;
use super::blur::{Blurring, Under, plan};
use super::buffer::{Buffer, CAPACITY, Frame};
use super::cache::{Cache, Limits, Upload};
use super::commands::Commands;
use super::device::Device;
use super::export::{self, Export};
use super::gbm;
use super::image::Image;
use super::import;
use super::instances;
use super::pipeline::Pipeline;
use super::store;
use super::textures::Textures;
use crate::backend::drm_node::DrmNode;
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;
use crate::surface::dmabuf::Offered;

/// A frame that takes longer than this is a broken GPU.
const LIMIT: u64 = Duration::from_secs(2).as_nanos() as u64;

pub struct Renderer {
    // In the order they must be destroyed: the device last.
    images: Vec<Image>,
    readback: Option<Buffer>,
    blur: Blurring,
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
    /// The slots of the dmabufs in the frame.
    imported: Vec<u32>,
    /// The monitor being drawn for.
    target: u32,
    /// A submitted frame has not been waited for.
    drawing: bool,
    reads_clients: bool,
    /// A submission or its wait failed: the fence may still be in use, so
    /// nothing more may be submitted.
    broken: bool,
}

impl Drop for Renderer {
    fn drop(&mut self) {
        // A renderer given up on may still have work running, and nothing of
        // it may be freed under that. The fields drop after this.
        self.device.wait_idle();
    }
}

impl Renderer {
    /// On the GPU owning `wanted`, or the only one.
    pub fn new(wanted: Option<DrmNode>) -> Result<Self, Error> {
        Self::keeping(wanted, None)
    }

    /// The same, keeping what the driver compiled in the folder `kept` and
    /// taking it from there the next time.
    pub fn keeping(wanted: Option<DrmNode>, kept: Option<&Path>) -> Result<Self, Error> {
        let device = Device::open(wanted)?;
        let mut limits = Limits::default();
        limits.side = limits.side.min(device.largest_side);
        let textures = Textures::new(&device)?;
        let file = kept.map(|dir| device.cache_file(dir));
        let (pipeline, blur) = store::with(&device.raw, file.as_deref(), |cache| {
            let pipeline = Pipeline::new(&device.raw, textures.layout, cache)?;
            Ok((pipeline, Blurring::new(&device, cache)?))
        })?;
        Ok(Renderer {
            images: Vec::new(),
            readback: None,
            blur,
            frame: Frame::new(&device)?,
            pipeline,
            textures,
            commands: Commands::new(&device)?,
            device,
            cache: Cache::new(limits),
            uploads: Vec::new(),
            dropped: Vec::new(),
            refused: Vec::new(),
            imported: Vec::new(),
            target: 0,
            drawing: false,
            reads_clients: false,
            broken: false,
        })
    }

    /// Makes the next wait fail as if the GPU had not finished, so a test can
    /// run into it: a real time limit would race the GPU.
    #[cfg(feature = "hw")]
    pub fn spoil_next_wait(&mut self) {
        self.commands.spoil_next_wait();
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

    /// The formats clients may share with it as dmabufs, and the DRM node
    /// they should allocate on; none if the GPU cannot import them.
    pub fn client_formats(&self) -> Option<(DrmNode, Vec<Offered>)> {
        let node = self.device.gpu.render.or(self.device.gpu.primary)?;
        let formats = match self.device.gpu.export {
            true => import::sampled(&self.device),
            false => Vec::new(),
        };
        (!formats.is_empty()).then_some((node, formats))
    }

    /// Forgets all images, to make new ones of another size or kind.
    pub fn reset(&mut self) -> Result<(), Error> {
        self.finish()?;
        self.images.clear();
        self.readback = None;
        self.blur.forget();
        Ok(())
    }

    /// Has shared images allocated on `card`, the display's own descriptor;
    /// say so before the first one.
    pub fn allocate_on(&mut self, card: OwnedFd) -> Result<(), Error> {
        gbm::allocate_on(&self.device, card)
    }

    /// Adds an image of `size` shared as a dmabuf in one of `modifiers`; it
    /// is drawn with its index, counted from 0 since the last `reset` where
    /// none was let go.
    pub fn share(&mut self, size: Size, modifiers: &[u64]) -> Result<Export, Error> {
        Ok(self.share_at(size, modifiers)?.1)
    }

    /// The same, with the index it is drawn with: the first one free.
    pub fn share_at(&mut self, size: Size, modifiers: &[u64]) -> Result<(usize, Export), Error> {
        self.finish()?;
        let (image, export) = Image::shared(&self.device, self.commands.pool, size, modifiers)?;
        Ok((self.add(image)?, export))
    }

    /// Lets the image of this index go; the others keep theirs.
    pub fn unshare(&mut self, index: usize) -> Result<(), Error> {
        self.finish()?;
        if let Some(image) = self.images.get_mut(index) {
            *image = Image::vacant(&self.device, self.commands.pool);
        }
        Ok(())
    }

    /// What is drawn from now on is for this one of the monitors, below 32:
    /// each keeps the textures of what it shows while another is drawn.
    pub fn on(&mut self, monitor: u32) {
        self.target = monitor;
    }

    /// Monitor `monitor` shows nothing any more.
    pub fn forget(&mut self, monitor: u32) -> Result<(), Error> {
        self.finish()?;
        self.cache.leave(monitor);
        self.blur.leave(monitor);
        Ok(())
    }

    fn add(&mut self, image: Image) -> Result<usize, Error> {
        let prepared =
            self.commands
                .prepare(&image, &self.frame, &self.pipeline, self.textures.set);
        let index = match self.images.iter().position(Image::is_vacant) {
            Some(free) => {
                self.images[free] = image;
                free
            }
            None => {
                self.images.push(image);
                self.images.len() - 1
            }
        };
        self.checked(prepared)?;
        Ok(index)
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
        // Whatever earlier frames copied from, they are done with.
        pixels.unpin();
        if self.images.get(index).is_none_or(Image::is_vacant) {
            return Err(Error::NoFrame);
        }
        self.uploads.clear();
        self.dropped.clear();
        self.cache.plan(
            scene,
            self.target,
            |key| pixels.image(key),
            &mut self.uploads,
            &mut self.dropped,
        );
        self.dropped.iter().for_each(|&s| self.textures.discard(s));
        self.refused.clear();
        self.imported.clear();
        self.imported.extend(self.cache.imported());
        let recorded = self.textures.record(
            &self.device,
            [self.commands.upload, self.commands.after],
            (&self.uploads, &self.imported),
            pixels,
            &mut self.refused,
        );
        let recorded = recorded.inspect_err(|_| self.cache.clear())?;
        if recorded.retry {
            let copies = self.uploads.iter().filter(|u| u.image.import.is_none());
            copies.for_each(|upload| self.cache.retry(upload));
        }
        self.refused
            .iter()
            .for_each(|&slot| self.cache.refuse(slot));
        // A dmabuf that was refused just now was not taken from its client.
        if self.refused.iter().any(|slot| self.imported.contains(slot)) {
            return Err(Error::NoFrame);
        }
        let planned = self
            .blur
            .plan(&self.device, &self.textures, self.target, scene);
        self.checked(planned)?;
        self.write(scene, areas)?;
        let blurs = !self.blur.work.is_empty();
        if blurs {
            let with = (&self.pipeline, self.textures.set);
            let recorded = self
                .blur
                .record(&self.commands, scene.size, &self.frame, with);
            self.checked(recorded)?;
        }
        let image = &self.images[index];
        let parts = [recorded.before, blurs, recorded.after];
        let submitted = self.commands.submit_frame(image, parts);
        self.checked(submitted)?;
        self.images[index].fresh = false;
        self.drawing = true;
        self.reads_clients = recorded.reads_clients;
        Ok(())
    }

    /// Writes the rectangles of the frame, making room first if there are
    /// more than ever before.
    fn write(&mut self, scene: &Scene, areas: &[Rect]) -> Result<(), Error> {
        let (mut shown, mut count) = self.put(scene, areas);
        if count > CAPACITY {
            return Err(Error::TooMuch);
        }
        if count > self.frame.room {
            self.grow(count)?;
            (shown, count) = self.put(scene, areas);
        }
        debug_assert!(count >= shown);
        self.frame.count(shown as u32);
        Ok(())
    }

    /// Writes the rectangles there is room for: the frame's, then those of
    /// what lies under each blurred picture to make. Counts the frame's, and
    /// all.
    fn put(&mut self, scene: &Scene, areas: &[Rect]) -> (usize, usize) {
        let (cache, frame, blur) = (&self.cache, &mut self.frame, &mut self.blur);
        let mut count = 0;
        let mut put = |below: usize, areas: &[Rect], blur: &Blurring, count: &mut usize| {
            instances::each_below(
                scene,
                below,
                areas,
                |key| cache.texture(key),
                |key| blur.slot(key),
                |instance| {
                    if *count < frame.room {
                        frame.put(*count, instance);
                    }
                    *count += 1;
                },
            );
        };
        put(scene.elements.len(), areas, blur, &mut count);
        let shown = count;
        blur.under.clear();
        for index in 0..blur.work.len() {
            let work = blur.work[index];
            let under = [plan::places(work.backdrop, scene.size).under];
            let first = count;
            put(work.at, &under, blur, &mut count);
            blur.under.push(Under {
                first: first as u32,
                count: (count - first) as u32,
            });
        }
        (shown, count)
    }

    /// How many blurred pictures have been made so far.
    pub fn blurred(&self) -> u64 {
        self.blur.made
    }

    /// Nothing is in flight: the last frame has been waited for.
    fn grow(&mut self, count: usize) -> Result<(), Error> {
        self.frame.grow(&self.device, count)?;
        let set = self.textures.set;
        for index in 0..self.images.len() {
            let image = &self.images[index];
            if image.is_vacant() {
                continue;
            }
            let recorded = self
                .commands
                .record_draw(image, &self.frame, &self.pipeline, set);
            self.checked(recorded)?;
        }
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

    /// Whether the frame being drawn copies from clients' memory.
    /// Whether clients' sealed memory is read where it is, rather than
    /// copied through the CPU.
    pub fn imports_client_memory(&self) -> bool {
        self.textures.imports_client_memory()
    }

    pub fn reads_clients(&self) -> bool {
        self.drawing && self.reads_clients
    }

    /// Whether a frame is still being drawn; one that is done is finished
    /// with. Never waits for the GPU.
    pub fn busy(&mut self) -> Result<bool, Error> {
        self.usable()?;
        if !self.drawing {
            return Ok(false);
        }
        let done = self.commands.done();
        if !done.inspect_err(|_| self.broken = true)? {
            return Ok(true);
        }
        self.finish()?;
        Ok(false)
    }

    /// While a thread waits for the last frame, what turns readable once it
    /// is drawn; [`Renderer::busy`] takes it then.
    pub fn waiting_on(&self) -> Option<BorrowedFd<'_>> {
        self.commands.watched()
    }

    /// Whether frames drawn into shared images get a fence; if not a thread
    /// waits for them.
    pub fn fences_frames(&self) -> bool {
        self.device.gpu.fences_frames()
    }

    /// The fence of the last frame drawn into a shared image, once; without
    /// one the frame is to be waited for with [`Renderer::finish`].
    pub fn take_fence(&mut self) -> Option<OwnedFd> {
        self.commands.take_fence()
    }

    /// Waits for the frame being drawn, if any, and returns what drawing it
    /// took on the GPU.
    pub fn finish(&mut self) -> Result<Option<Duration>, Error> {
        self.usable()?;
        if !self.drawing {
            return Ok(None);
        }
        self.drawing = false;
        let waited = self.commands.wait(LIMIT);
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
        let waited = self.commands.wait(LIMIT);
        self.broken |= waited.is_err();
        waited?;
        pixels.clear();
        pixels.extend_from_slice(buffer.words());
        Ok(())
    }
}
