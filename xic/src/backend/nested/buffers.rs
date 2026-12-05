//! The window's two frame buffers and showing a scene in them.

use std::io;

use layout::{Rect, Size};
use wire::proto::{wl_buffer, wl_shm, wl_shm_pool};

use super::Nested;
use super::gpu::Painter;
use super::objects::Role;
use super::swap::Next;
use crate::backend::shm::Mapping;
use crate::render::cpu::{self, Canvas, Pixels};
use crate::render::scene::Scene;

const COUNT: usize = 2;

#[derive(Default)]
struct Buffer {
    id: u32,
    serial: u32,
    /// The host may still be reading it.
    busy: bool,
    /// What it holds, if anything.
    holds: Option<Scene>,
}

#[derive(Default)]
pub struct Buffers {
    memory: Option<(u32, Mapping)>,
    size: Size,
    buffers: [Buffer; COUNT],
    /// What the window shows.
    shown: Scene,
    /// Reused for every frame: what changed on screen, and in one buffer.
    changed: Vec<Rect>,
    stale: Vec<Rect>,
}

impl Buffers {
    /// The host is done with a buffer. A replaced one is ignored.
    pub fn release(&mut self, serial: u32) {
        let found = self.buffers.iter_mut().find(|b| b.serial == serial);
        if let Some(buffer) = found {
            buffer.busy = false;
        }
    }

    fn free(&self) -> Option<usize> {
        self.buffers.iter().position(|b| !b.busy)
    }
}

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// Committed, or already on screen.
    Done,
    /// Not now: try again after the host's next answer.
    Later,
}

impl Nested {
    /// Whether the window already shows a frame of this size.
    pub(super) fn shows(&self, size: Size) -> bool {
        match self.painter {
            Painter::Cpu => self.buffers.size == size && !self.buffers.shown.elements.is_empty(),
            _ => self.gpu_shows(size),
        }
    }

    /// Whether a frame could be committed now.
    pub fn ready(&self) -> bool {
        let free = match &self.painter {
            Painter::Cpu => self.buffers.free().is_some(),
            Painter::Awaiting(_) => false,
            Painter::Gpu(window) => window.swap.next() != Next::Wait,
        };
        self.setup.configured && !self.waiting && !self.holding() && free
    }

    /// Shows `scene`, drawing only what changed. With `again`, asks the host
    /// to say when the next frame is due.
    pub fn present(
        &mut self,
        scene: &Scene,
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        if !self.setup.configured || self.waiting || self.holding() {
            return Ok(Presented::Later);
        }
        match self.painter {
            Painter::Cpu => {}
            Painter::Awaiting(_) => return Ok(Presented::Later),
            Painter::Gpu(_) => return self.present_gpu(scene, again, pixels),
        }
        if self.buffers.size != scene.size {
            self.allocate(scene.size)?;
        }
        let shown = (!self.buffers.shown.elements.is_empty()).then_some(&self.buffers.shown);
        let mut changed = std::mem::take(&mut self.buffers.changed);
        cpu::damage(shown, scene, &mut changed);
        let result = if changed.is_empty() && !again {
            Ok(Presented::Done)
        } else {
            // A host may not repaint, nor call back, for a commit that
            // damages nothing.
            if changed.is_empty() {
                changed.push(Rect::new(0, 0, 1, 1));
            }
            self.commit(scene, &changed, again, pixels)
        };
        self.buffers.changed = changed;
        result
    }

    fn commit(
        &mut self,
        scene: &Scene,
        changed: &[Rect],
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        let Some(index) = self.buffers.free() else {
            return Ok(Presented::Later);
        };
        self.draw(index, scene, pixels);
        let buffer = self.buffers.buffers[index].id;
        let picture = self.picture();
        self.attach(buffer, changed, again, picture)?;
        self.buffers.buffers[index].busy = true;
        self.buffers.shown.copy_from(scene);
        Ok(Presented::Done)
    }

    /// Brings a free buffer up to date, redrawing what differs from its own
    /// old content.
    fn draw(&mut self, index: usize, scene: &Scene, clients: &mut impl Pixels) {
        let Buffers {
            memory,
            size,
            buffers,
            stale,
            ..
        } = &mut self.buffers;
        let Some((_, mapping)) = memory else {
            return;
        };
        let length = size.w as usize * size.h as usize;
        let buffer = &mut buffers[index];
        cpu::damage(buffer.holds.as_ref(), scene, stale);
        let pixels = &mut mapping.pixels()[index * length..][..length];
        Canvas {
            pixels,
            size: *size,
        }
        .draw(scene, stale, clients);
        buffer.holds.get_or_insert_default().copy_from(scene);
    }

    /// Replaces the buffers with ones of `size`.
    fn allocate(&mut self, size: Size) -> io::Result<()> {
        self.discard()?;
        let (w, h) = (size.w.max(1), size.h.max(1));
        let stride = w
            .checked_mul(4)
            .ok_or_else(|| super::broken("window too wide"))?;
        let length = w as usize * h as usize;
        let mapping = Mapping::new(length.saturating_mul(COUNT))?;
        let pool = self.objects.add(Role::Pool)?;
        let (shm, fd, bytes) = (self.setup.shm, mapping.share()?, mapping.bytes() as i32);
        self.send(|out| wl_shm::req::create_pool(out, shm, pool, fd, bytes))?;
        for index in 0..COUNT {
            let serial = self.next_serial();
            let id = self.objects.add(Role::Buffer(serial))?;
            let offset = (index * length * 4) as i32;
            let format = wl_shm::format::XRGB8888;
            self.send(|out| {
                wl_shm_pool::req::create_buffer(out, pool, id, offset, w, h, stride, format)
            })?;
            self.buffers.buffers[index] = Buffer {
                id,
                serial,
                ..Buffer::default()
            };
        }
        self.buffers.memory = Some((pool, mapping));
        self.buffers.size = size;
        self.buffers.shown.elements.clear();
        Ok(())
    }

    fn discard(&mut self) -> io::Result<()> {
        let Some((pool, _)) = self.buffers.memory.take() else {
            return Ok(());
        };
        let ids = self.buffers.buffers.each_ref().map(|b| b.id);
        self.send(|out| {
            ids.into_iter()
                .try_for_each(|id| wl_buffer::req::destroy(out, id))?;
            wl_shm_pool::req::destroy(out, pool)
        })
    }
}
