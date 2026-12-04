//! Showing the window with Vulkan: the GPU draws what changed into images
//! shared with the host as dmabufs.

use std::io;

use layout::{Rect, Size};
use wire::proto::{wl_buffer, wl_surface, zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};

use super::dmabuf::{self, XRGB8888};
use super::objects::Role;
use super::swap::{Next, Swap};
use super::{Nested, Presented, broken};
use crate::backend::drm_node::DrmNode;
use crate::log::Level;
use crate::render::cpu::{self, Pixels};
use crate::render::scene::Scene;
use crate::render::vulkan::{Export, Renderer};
use crate::surface::dmabuf::Offered;

pub struct GpuWindow {
    renderer: Renderer,
    /// What both the host and the GPU take.
    modifiers: Vec<u64>,
    pub swap: Swap,
    /// The host's buffers of the images, by their index.
    buffers: Vec<u32>,
    size: Size,
    /// What the window shows.
    shown: Scene,
    /// Reused for every frame: what changed on screen, and in one image.
    changed: Vec<Rect>,
    stale: Vec<Rect>,
}

/// How the window is drawn.
#[derive(Default)]
pub enum Painter {
    /// Into shared memory, by the CPU.
    #[default]
    Cpu,
    /// With Vulkan, once the host has said what it takes; on the GPU named,
    /// or else the host's.
    Awaiting(Option<DrmNode>),
    Gpu(Box<GpuWindow>),
}

fn failed(error: impl std::fmt::Display) -> io::Error {
    broken(&format!("Vulkan: {error}"))
}

impl Nested {
    /// Draws with Vulkan if the host and the machine allow it, on the GPU of
    /// `named` or else the host's. Call before the first read.
    pub fn use_vulkan(&mut self, named: Option<DrmNode>) {
        self.painter = Painter::Awaiting(named);
    }

    /// The dmabuf formats and node clients may share, once, when known.
    pub fn take_offer(&mut self) -> Option<(DrmNode, Vec<Offered>)> {
        self.offer.take()
    }

    /// Whether the window is drawn by the GPU.
    pub fn on_gpu(&self) -> bool {
        matches!(self.painter, Painter::Gpu(_))
    }

    /// The host is done with one of our buffers.
    pub(super) fn release(&mut self, serial: u32) {
        match &mut self.painter {
            Painter::Gpu(window) => window.swap.release(serial),
            _ => self.buffers.release(serial),
        }
    }

    /// Goes on with the CPU renderer, saying why.
    pub(super) fn without_vulkan(&mut self, why: &str) {
        crate::log!(Level::Warn, "drawing with the CPU: {why}");
        self.painter = Painter::Cpu;
    }

    /// The host has said all it takes: starts Vulkan if it can be used.
    pub(super) fn start_vulkan(&mut self) {
        let Painter::Awaiting(named) = self.painter else {
            return;
        };
        let feedback = &self.setup.feedback;
        let renderer = match Renderer::new(named.or(feedback.device)) {
            Ok(renderer) => renderer,
            Err(error) => return self.without_vulkan(&error.to_string()),
        };
        let modifiers = dmabuf::common(&feedback.modifiers, &renderer.modifiers());
        if modifiers.is_empty() {
            return self.without_vulkan("the host and the GPU share no dmabuf layout");
        }
        crate::log!(Level::Info, "drawing on {}", renderer.description());
        self.offer = renderer.client_formats();
        self.painter = Painter::Gpu(Box::new(GpuWindow {
            renderer,
            modifiers,
            swap: Swap::default(),
            buffers: Vec::new(),
            size: Size::default(),
            shown: Scene::default(),
            changed: Vec::new(),
            stale: Vec::new(),
        }));
    }

    /// `present` with the GPU. A renderer that fails is given up for the
    /// CPU's.
    pub(super) fn present_gpu(
        &mut self,
        scene: &Scene,
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        let Painter::Gpu(mut window) = std::mem::take(&mut self.painter) else {
            return Ok(Presented::Later);
        };
        match self.frame(&mut window, scene, again, pixels) {
            Ok(presented) => {
                self.painter = Painter::Gpu(window);
                Ok(presented)
            }
            Err(error) => {
                self.without_vulkan(&error.to_string());
                Ok(Presented::Later)
            }
        }
    }

    fn frame(
        &mut self,
        window: &mut GpuWindow,
        scene: &Scene,
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        if window.size != scene.size {
            self.forget(window)?;
            window.size = scene.size;
        }
        let shown = (!window.shown.elements.is_empty()).then_some(&window.shown);
        cpu::damage(shown, scene, &mut window.changed);
        if window.changed.is_empty() {
            if !again {
                return Ok(Presented::Done);
            }
            // A host may not repaint, nor call back, for a commit that
            // damages nothing.
            window.changed.push(Rect::new(0, 0, 1, 1));
        }
        let index = match window.swap.next() {
            Next::Use(index) => index,
            Next::Make => self.make(window)?,
            Next::Wait => return Ok(Presented::Later),
        };
        cpu::damage(window.swap.holds(index), scene, &mut window.stale);
        window
            .renderer
            .draw_image(index, scene, &window.stale, pixels)
            .map_err(failed)?;
        // The host is given the image once it is drawn.
        window.renderer.finish().map_err(failed)?;
        let buffer = window.buffers[index];
        self.attach(buffer, &window.changed, again)?;
        window.swap.committed(index, scene);
        window.shown.copy_from(scene);
        Ok(Presented::Done)
    }

    /// Another image and the host's buffer of it.
    fn make(&mut self, window: &mut GpuWindow) -> io::Result<usize> {
        let export = window
            .renderer
            .share(window.size, &window.modifiers)
            .map_err(failed)?;
        let serial = self.next_serial();
        let buffer = self.host_buffer(serial, window.size, export)?;
        window.buffers.push(buffer);
        Ok(window.swap.add(serial))
    }

    /// Makes the host's buffer of an exported image, known to us as `serial`.
    fn host_buffer(&mut self, serial: u32, size: Size, export: Export) -> io::Result<u32> {
        // In the order the requests name them: the host refuses a new id that
        // skips one.
        let params = self.objects.add(Role::BufferParams)?;
        let buffer = self.objects.add(Role::Buffer(serial))?;
        let dmabuf = self.setup.dmabuf;
        self.send(|out| zwp_linux_dmabuf_v1::req::create_params(out, dmabuf, params))?;
        let (high, low) = ((export.modifier >> 32) as u32, export.modifier as u32);
        for (plane, &(offset, stride)) in (0..).zip(&export.planes) {
            let fd = export.fd.try_clone()?;
            self.send(|out| {
                zwp_linux_buffer_params_v1::req::add(
                    out, params, fd, plane, offset, stride, high, low,
                )
            })?;
        }
        self.send(|out| {
            zwp_linux_buffer_params_v1::req::create_immed(
                out, params, buffer, size.w, size.h, XRGB8888, 0,
            )?;
            zwp_linux_buffer_params_v1::req::destroy(out, params)
        })?;
        Ok(buffer)
    }

    /// Drops the images and the host's buffers of them.
    fn forget(&mut self, window: &mut GpuWindow) -> io::Result<()> {
        for buffer in window.buffers.drain(..) {
            self.send(|out| wl_buffer::req::destroy(out, buffer))?;
        }
        window.swap.clear();
        window.shown.elements.clear();
        window.renderer.reset().map_err(failed)
    }

    /// Whether the GPU's window already shows a frame of this size.
    pub(super) fn gpu_shows(&self, size: Size) -> bool {
        matches!(&self.painter, Painter::Gpu(w) if w.size == size && !w.shown.elements.is_empty())
    }

    /// Commits `buffer` with its damage, asking for a frame callback if
    /// `again`.
    pub(super) fn attach(&mut self, buffer: u32, changed: &[Rect], again: bool) -> io::Result<()> {
        let surface = self.setup.surface;
        self.send(|out| {
            wl_surface::req::attach(out, surface, Some(buffer), 0, 0)?;
            changed.iter().try_for_each(|r| {
                wl_surface::req::damage_buffer(out, surface, r.loc.x, r.loc.y, r.size.w, r.size.h)
            })
        })?;
        if again {
            let callback = self.objects.add(Role::FrameCallback)?;
            self.send(|out| wl_surface::req::frame(out, surface, callback))?;
            self.waiting = true;
        }
        self.send(|out| wl_surface::req::commit(out, surface))
    }
}

#[cfg(test)]
mod tests;
