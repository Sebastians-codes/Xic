//! Showing the window with Vulkan: the GPU draws what changed into images
//! shared with the host as dmabufs.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::PathBuf;

use layout::{Rect, Size};
use wire::proto::{wl_buffer, wl_surface, zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};

use super::dmabuf::{self, XRGB8888};
use super::objects::Role;
use super::swap::{Next, Swap};
use super::{Nested, Presented, broken};
use crate::backend::drm_node::DrmNode;
use crate::backend::fence::{self, Access};
use crate::backend::gpu_heard::{self, Waiting};
use crate::log::Level;
use crate::render::blur;
use crate::render::capture::{self, Picture};
use crate::render::cpu::{self, Pixels};
use crate::render::scene::Scene;
use crate::render::vulkan::{self, Export, Renderer};
use crate::surface::dmabuf::Offered;

pub struct GpuWindow {
    renderer: Renderer,
    /// What both the host and the GPU take.
    modifiers: Vec<u64>,
    pub swap: Swap,
    /// The host's buffers of the images, by their index.
    buffers: Vec<u32>,
    /// The images' dmabufs, by their index.
    images: Vec<OwnedFd>,
    /// The fence of the last frame.
    fence: Option<OwnedFd>,
    /// That frame is new: what it sampled is not yet told of it.
    fresh: bool,
    /// A frame waits for the one before it to be drawn.
    blocked: bool,
    size: Size,
    /// What the window shows.
    shown: Scene,
    /// Reused for every frame: what changed on screen, and in one image.
    changed: Vec<Rect>,
    stale: Vec<Rect>,
    blurred: blur::Spread,
}

impl GpuWindow {
    /// Makes whoever reads the image just drawn wait until it is: its fence
    /// goes with the dmabuf; where it has none, a thread waits for the frame
    /// and the commit to the host waits for that thread. If neither can be
    /// done, we wait here.
    fn hand_over(&mut self, index: usize) -> Result<(), vulkan::Error> {
        self.fence = self.renderer.take_fence();
        let attached = self.fence.as_ref().is_some_and(|f| {
            let image = self.images[index].as_fd();
            let attached = fence::attach(image, f.as_fd(), Access::Write);
            let failed = attached.as_ref().err();
            failed.inspect(|e| crate::log!(Level::Debug, "waiting for a frame: {e}"));
            attached.is_ok()
        });
        // Only a fence goes to what the frame sampled.
        self.fresh = attached;
        if !attached {
            let watched = self.renderer.waiting_on();
            self.fence = watched.and_then(|done| done.try_clone_to_owned().ok());
            if self.fence.is_none() {
                self.renderer.finish()?;
            }
        }
        Ok(())
    }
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

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

/// The folder of [`cache_folder`] for this process's environment.
pub fn kept_folder() -> Option<PathBuf> {
    cache_folder(env("XDG_CACHE_HOME"), env("HOME"))
}

/// Where the renderer keeps what the driver compiled: `xic` in the user's
/// cache folder; nowhere without an absolute path to one.
fn cache_folder(cache: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let absolute = |p: PathBuf| p.is_absolute().then_some(p);
    let base = cache
        .and_then(absolute)
        .or_else(|| home.and_then(absolute).map(|h| h.join(".cache")))?;
    Some(base.join("xic"))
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

    /// Whether blur can be drawn, once each time that changes: the GPU's
    /// renderer blurs, the CPU's never.
    pub fn take_blurs(&mut self) -> Option<bool> {
        self.blurs.take()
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
        self.drop_held();
        crate::log!(Level::Warn, "drawing with the CPU: {why}");
        self.painter = Painter::Cpu;
        self.blurs = Some(false);
    }

    /// The host has said all it takes: starts Vulkan if it can be used.
    pub(super) fn start_vulkan(&mut self) {
        let Painter::Awaiting(named) = self.painter else {
            return;
        };
        let feedback = &self.setup.feedback;
        let kept = kept_folder();
        let renderer = match Renderer::keeping(named.or(feedback.device), kept.as_deref()) {
            Ok(renderer) => renderer,
            Err(error) => return self.without_vulkan(&error.to_string()),
        };
        let modifiers = dmabuf::common(&feedback.modifiers, &renderer.modifiers());
        if modifiers.is_empty() {
            return self.without_vulkan("the host and the GPU share no dmabuf layout");
        }
        crate::log!(Level::Info, "drawing on {}", renderer.description());
        self.offer = renderer.client_formats();
        self.blurs = Some(true);
        self.painter = Painter::Gpu(Box::new(GpuWindow {
            renderer,
            modifiers,
            swap: Swap::default(),
            buffers: Vec::new(),
            images: Vec::new(),
            fence: None,
            fresh: false,
            blocked: false,
            size: Size::default(),
            shown: Scene::default(),
            changed: Vec::new(),
            stale: Vec::new(),
            blurred: Default::default(),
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
        // Rather than wait for the GPU, the frame is shown later.
        window.blocked = window.renderer.busy().map_err(failed)?;
        if window.blocked {
            return Ok(Presented::Later);
        }
        if window.size != scene.size {
            self.forget(window)?;
            window.size = scene.size;
        }
        let shown = (!window.shown.elements.is_empty()).then_some(&window.shown);
        cpu::damage(shown, scene, &mut window.changed);
        // A change under a blur, within its reach, shows all over its area.
        window.blurred.spread(shown, scene, &mut window.changed);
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
        let holds = window.swap.holds(index);
        cpu::damage(holds, scene, &mut window.stale);
        window.blurred.spread(holds, scene, &mut window.stale);
        window
            .renderer
            .draw_image(index, scene, &window.stale, pixels)
            .map_err(failed)?;
        window.hand_over(index).map_err(failed)?;
        let buffer = window.buffers[index];
        let fence = window.fence.as_ref().map(AsFd::as_fd);
        self.commit_when(buffer, &window.changed, again, fence)?;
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
        let image = export.fd.try_clone()?;
        let buffer = self.host_buffer(serial, window.size, export)?;
        window.buffers.push(buffer);
        window.images.push(image);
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
        window.images.clear();
        window.shown.elements.clear();
        window.renderer.reset().map_err(failed)
    }

    /// The GPU's renderer, once it draws.
    pub fn renderer(&mut self) -> Option<&mut Renderer> {
        match &mut self.painter {
            Painter::Gpu(window) => Some(&mut window.renderer),
            Painter::Cpu | Painter::Awaiting(_) => None,
        }
    }

    /// A drawing that is under way is to be heard of when done.
    pub fn await_gpu(&mut self) {
        if let Painter::Gpu(window) = &mut self.painter {
            window.blocked = true;
        }
    }

    /// Draws `scene` for a program that captures the window; the GPU's is
    /// only started.
    pub fn capture(
        &mut self,
        scene: &Scene,
        picture: Picture<'_>,
        pixels: &mut impl Pixels,
    ) -> Result<(), String> {
        match &mut self.painter {
            Painter::Cpu => capture::cpu(scene, picture, pixels),
            Painter::Awaiting(_) => Err("the renderer has not started".to_owned()),
            Painter::Gpu(window) => {
                let drawn = window
                    .renderer
                    .capture_start(scene, picture.dmabuf(), pixels);
                drawn.map_err(|e| e.to_string())
            }
        }
    }

    /// The fence of a frame just committed, once: what that frame sampled is
    /// still being read until it signals.
    pub fn take_read_fence(&mut self) -> Option<BorrowedFd<'_>> {
        let Painter::Gpu(window) = &mut self.painter else {
            return None;
        };
        let fresh = std::mem::take(&mut window.fresh);
        window.fence.as_ref().filter(|_| fresh).map(AsFd::as_fd)
    }

    /// Whether the GPU still copies from clients' memory.
    pub fn reads_clients(&self) -> bool {
        matches!(&self.painter, Painter::Gpu(w) if w.renderer.reads_clients())
    }

    /// What to watch while the GPU is to be heard from: a picture waits to be
    /// committed, a frame to be drawn, or clients wait for their buffers;
    /// `deferred` says some wait for dmabufs the frame reads.
    pub fn gpu_wait(&self, deferred: bool) -> Option<BorrowedFd<'_>> {
        if let Some(fence) = self.held_fence() {
            return Some(fence);
        }
        let Painter::Gpu(window) = &self.painter else {
            return None;
        };
        if let Some(fence) = window.renderer.capture_wait() {
            return Some(fence);
        }
        let wanted = gpu_heard::watched(Waiting {
            commit: false,
            blocked: window.blocked,
            copying: window.renderer.reads_clients(),
            deferred: deferred && window.renderer.waiting_on().is_some(),
        });
        window.fence.as_ref().filter(|_| wanted).map(AsFd::as_fd)
    }

    /// The watched fence signalled.
    pub fn gpu_signalled(&mut self) {
        if let Err(error) = self.commit_held() {
            // A host that is gone is noticed when reading.
            crate::log!(Level::Warn, "a picture could not be committed: {error}");
        }
        let Painter::Gpu(window) = &mut self.painter else {
            return;
        };
        match window.renderer.busy() {
            Ok(busy) => window.blocked &= busy,
            Err(error) => self.without_vulkan(&error.to_string()),
        }
    }

    /// Whether a frame is reading clients' dmabufs with no fence to tell
    /// them when it is done.
    pub fn reading(&self) -> bool {
        matches!(&self.painter, Painter::Gpu(w) if w.renderer.waiting_on().is_some())
    }

    /// Whether the GPU's window already shows a frame of this size.
    pub(super) fn gpu_shows(&self, size: Size) -> bool {
        matches!(&self.painter, Painter::Gpu(w) if w.size == size && !w.shown.elements.is_empty())
    }

    /// Commits `buffer` with its damage, asking for a frame callback if
    /// `again`.
    /// `picture` is its number, if the host is to say when it shows it.
    pub(super) fn attach(
        &mut self,
        buffer: u32,
        changed: &[Rect],
        again: bool,
        picture: Option<u32>,
    ) -> io::Result<()> {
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
        if let Some(number) = picture {
            self.ask_timing(number)?;
        }
        self.send(|out| wl_surface::req::commit(out, surface))
    }
}

#[cfg(test)]
mod tests;
