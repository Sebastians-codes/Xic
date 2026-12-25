//! Pictures drawn for programs that capture the screen, beside the frames the
//! monitors are shown: into an image of our own, copied to memory we see, or
//! into the program's dmabuf. Starting one waits for nothing; it is in flight
//! as a frame is, one of the two at a time, until the GPU says it is done.

use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;

use ash::vk;
use layout::Rect;

use super::super::Error;
use super::super::ahead::Import;
use super::super::buffer::Buffer;
use super::super::image::Image;
use super::{At, Renderer};
use crate::render::capture::{Picture, Progress};
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;
use crate::surface::dmabuf::Dmabuf;

/// The most images kept to draw captures into.
const KEPT: usize = 4;

pub(super) struct Capture {
    /// The dmabuf it is, by its serial; ours otherwise.
    of: Option<u64>,
    pub image: Image,
}

/// The capture on its way.
#[derive(Default)]
pub(super) struct Taking {
    /// Where a picture read back lands: memory we see.
    pub words: Option<Buffer>,
    /// One was started and its end not yet taken; whether it is read back.
    started: Option<bool>,
    /// Something was drawn since, so it is long done.
    done: bool,
    /// What signals when it is done, where the GPU gives such fences.
    fence: Option<OwnedFd>,
    /// What is copied from, kept until that is done: its client may let go.
    pub holding: Option<Arc<Import>>,
    /// How many were copied.
    pub moved: u64,
}

impl Taking {
    /// Another picture is about to be drawn, the last one waited for.
    pub fn overtaken(&mut self) {
        self.done = self.started.is_some();
    }

    /// Nothing is in flight any more.
    pub fn finished(&mut self) {
        self.holding = None;
    }
}

impl Renderer {
    /// Starts drawing `scene` into `picture`: see [`Renderer::capture_start`].
    pub fn picture_start(
        &mut self,
        scene: &Scene,
        picture: &Picture<'_>,
        pixels: &mut impl Pixels,
    ) -> Result<(), Error> {
        match *picture {
            Picture::Memory { .. } => self.capture_start(scene, None, pixels),
            Picture::Dmabuf(dmabuf) => self.capture_start(scene, Some(dmabuf), pixels),
            Picture::Kept { key, opaque } => self.keep_start(scene, (key, opaque), pixels),
        }
    }

    /// Starts drawing `scene` for a program that captures it, into its
    /// dmabuf `into` or to be read back. The GPU is to be idle: else this
    /// waits for it.
    pub fn capture_start(
        &mut self,
        scene: &Scene,
        into: Option<&Dmabuf>,
        pixels: &mut impl Pixels,
    ) -> Result<(), Error> {
        self.finish()?;
        self.taking.started = None;
        let at = match into {
            None => self.own_capture(scene)?,
            Some(dmabuf) => {
                let index = self.imported_capture(scene, dmabuf)?;
                if let Some(import) = self.movable(scene, dmabuf, pixels) {
                    pixels.unpin();
                    return self.move_start(index, import);
                }
                At::Capture(index)
            }
        };
        self.take_start(at, into.is_none(), scene, pixels)
    }

    /// Starts drawing a picture aside, `read` back or not.
    pub(super) fn take_start(
        &mut self,
        at: At,
        read: bool,
        scene: &Scene,
        pixels: &mut impl Pixels,
    ) -> Result<(), Error> {
        self.taking.started = None;
        let whole = [Rect::new(0, 0, scene.size.w, scene.size.h)];
        self.draw_at(at, scene, &whole, pixels)?;
        self.taken(read)
    }

    /// A picture aside is under way, to be `read` back or not.
    pub(super) fn taken(&mut self, read: bool) -> Result<(), Error> {
        self.taking.started = Some(read);
        self.taking.done = false;
        self.taking.fence = self.commands.take_fence();
        if self.taking.fence.is_none() && self.commands.watched().is_none() {
            // Nothing would say when it is done: it is waited for.
            self.finish()?;
        }
        Ok(())
    }

    fn flying(&self) -> bool {
        self.taking.started.is_some() && !self.taking.done && self.drawing
    }

    /// While a capture is being drawn, what turns readable once it is.
    pub fn capture_wait(&self) -> Option<BorrowedFd<'_>> {
        let fence = self.taking.fence.as_ref().map(AsFd::as_fd);
        fence
            .or_else(|| self.commands.watched())
            .filter(|_| self.flying())
    }

    /// The fence of the capture being drawn, for what it reads of clients.
    pub fn capture_fence(&self) -> Option<BorrowedFd<'_>> {
        let fence = self.taking.fence.as_ref().map(AsFd::as_fd);
        fence.filter(|_| self.flying())
    }

    /// Whether what is being drawn is a capture.
    pub fn capturing(&self) -> bool {
        self.flying()
    }

    /// How the capture started last is doing; its end is told once. Never
    /// waits, nor asks the GPU: [`Renderer::busy`] does that.
    pub fn captured(&mut self) -> Progress<'_> {
        if self.flying() {
            return Progress::Pending;
        }
        let Some(read) = self.taking.started.take() else {
            return Progress::Lost;
        };
        if self.broken {
            return Progress::Lost;
        }
        match read {
            false => Progress::Done(None),
            true => match &mut self.taking.words {
                Some(buffer) => Progress::Done(Some(buffer.words())),
                None => Progress::Lost,
            },
        }
    }

    /// Lets go of what captures read back were drawn into, a picture of a
    /// monitor's size and more, unless one is on its way.
    pub fn forget_captures(&mut self) {
        if !self.flying() {
            self.captures.retain(|c| c.of.is_some());
            self.taking.words = None;
        }
    }

    fn own_capture(&mut self, scene: &Scene) -> Result<At, Error> {
        let length = scene.size.w.max(1) as usize * scene.size.h.max(1) as usize;
        if self.taking.words.as_ref().is_none_or(|b| b.words != length) {
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            self.taking.words = Some(Buffer::new(&self.device, length, usage)?);
        }
        let fits = |c: &Capture| c.of.is_none() && c.image.size == scene.size;
        if let Some(index) = self.captures.iter().position(fits) {
            return Ok(At::Capture(index));
        }
        self.captures.retain(|c| c.of.is_some());
        let mut image = Image::offscreen(&self.device, self.commands.pool, scene.size)?;
        // A window alone doesn't cover all of it.
        image.cleared = true;
        Ok(At::Capture(self.keep(Capture { of: None, image })?))
    }

    fn imported_capture(&mut self, scene: &Scene, dmabuf: &Dmabuf) -> Result<usize, Error> {
        if (dmabuf.width, dmabuf.height) != (scene.size.w, scene.size.h) {
            return Err(Error::NoFrame);
        }
        let of = Some(dmabuf.serial);
        if let Some(index) = self.captures.iter().position(|c| c.of == of) {
            return Ok(index);
        }
        let image = Image::target(&self.device, self.commands.pool, dmabuf)?;
        self.keep(Capture { of, image })
    }

    /// Keeps another image, letting the oldest go if there are too many.
    fn keep(&mut self, capture: Capture) -> Result<usize, Error> {
        if self.captures.len() == KEPT {
            self.captures.remove(0);
        }
        let set = self.textures.set;
        let prepared = self
            .commands
            .prepare(&capture.image, &self.frame, &self.pipeline, set);
        self.captures.push(capture);
        self.checked(prepared)?;
        Ok(self.captures.len() - 1)
    }
}
