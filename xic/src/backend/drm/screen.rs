//! One display being shown on: its images, which of them is on screen, and
//! the commits that flip between them.

use std::io;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::time::Duration;

use layout::{Rect, Size};

use super::atomic::{Other, Pipe, Request};
use super::card::Card;
use super::flips::{Commit, Flips, IMAGES, Source};
use super::plan::{self, Plan};
use super::scanout::{self, Scanout};
use super::screens::Key;
use super::uapi;
use super::vrr::Vrr;
use crate::backend::nested::Presented;
use crate::config;
use crate::log::Level;
use crate::render::blur::Spread;
use crate::render::cpu::{self, Pixels};
use crate::render::scene::Scene;
use crate::render::vulkan::Renderer;

mod direct;
mod pointer;
mod refusal;

pub(super) use refusal::named;

/// The GPU, which every display shares.
pub struct Gpu {
    pub renderer: Renderer,
    /// The fence of the last frame, and whether what it reads is yet to be
    /// told of it.
    pub fence: Option<OwnedFd>,
    pub fresh: bool,
}

/// What was last drawn into a scanout image.
#[derive(Default)]
struct Held {
    holds: Scene,
    drawn: bool,
}

pub struct Screen {
    pub number: u32,
    pub plan: Plan,
    pub size: Size,
    mode_blob: u32,
    scanout: [Scanout; IMAGES],
    held: [Held; IMAGES],
    direct: direct::Direct,
    /// The cursor plane, where the pointer goes on one.
    pointer: Option<pointer::Pointer>,
    /// When the last flip happened.
    pub vblank: Option<Duration>,
    pub flips: Flips,
    pub vrr: Vrr,
    /// The number of the picture made, until taken.
    pub composed: Option<u32>,
    /// The monitor may show something else by now than its picture does.
    pub want: bool,
    /// A commit was refused for now: it is to be tried again at once.
    pub refused: bool,
    /// Reused for every frame: what changed on screen, and in one image.
    changed: Vec<Rect>,
    stale: Vec<Rect>,
    blurred: Spread,
}

pub(super) fn failed(what: &str, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{what}: {error}"))
}

impl Screen {
    /// The images and the mode of `plan`, not yet on screen. Its pictures are
    /// numbered from after `base`.
    pub fn new(number: u32, plan: Plan, base: u32, gpu: &mut Gpu, card: &Card) -> io::Result<Self> {
        let size = Size {
            w: plan.mode.hdisplay.into(),
            h: plan.mode.vdisplay.into(),
        };
        let scanout = scanout::make(&mut gpu.renderer, card, size, &plan.modifiers)?;
        let mode_blob = card.create_blob(&plan.mode.bytes())?;
        let vrr = Vrr::of(plan.vrr_capable);
        let pointer = pointer::of(card, &plan);
        Ok(Screen {
            number,
            plan,
            size,
            mode_blob,
            scanout,
            held: Default::default(),
            direct: Default::default(),
            pointer,
            vblank: None,
            flips: Flips::starting(base),
            vrr,
            composed: None,
            want: true,
            refused: false,
            changed: Vec::new(),
            stale: Vec::new(),
            blurred: Spread::default(),
        })
    }

    /// One of its images' framebuffers, as a test of its mode set names one.
    pub(super) fn first_framebuffer(&self) -> u32 {
        self.scanout[0].framebuffer
    }

    pub fn key(&self) -> Key {
        Key {
            connector: self.plan.pipe.connector,
            mode: self.plan.mode,
            id: self.plan.id.clone(),
        }
    }

    /// Shows `scene`, composed or, if `direct` allows, straight from the
    /// client's buffer that is all of it; `again` asks to be told of the next
    /// refresh. `kept` are the ways of the other displays already set, which
    /// a mode set leaves as they are. The GPU is idle.
    pub fn present(
        &mut self,
        gpu: &mut Gpu,
        card: &Card,
        kept: &[Pipe],
        scene: &Scene,
        (again, direct): (bool, bool),
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        if !self.flips.ready() || scene.size != self.size {
            return Ok(Presented::Later);
        }
        self.vrr.want(config::VRR, scene.fullscreen);
        if direct && let Some(shown) = self.directly(gpu, card, scene, again, pixels)? {
            return Ok(shown);
        }
        // With a client's buffer on screen, all of ours changes it.
        let front = match self.flips.front() {
            Some(Source::Image(image)) => Some(image),
            Some(Source::Client { .. } | Source::Kept) | None => None,
        };
        let shown = front.map(|i| &self.held[i].holds);
        cpu::damage(shown, scene, &mut self.changed);
        // A change under a blur, within its reach, shows all over its area.
        self.blurred.spread(shown, scene, &mut self.changed);
        if let Some(front) = front.filter(|_| self.changed.is_empty()) {
            // The same picture once more tells of the next refresh.
            if again || self.vrr.change().is_some() {
                let commit = self.flips.picture(Source::Image(front), again);
                let shown = self.commit(gpu, card, kept, commit, false)?;
                return Ok(self.made(commit, shown));
            }
            self.want = false;
            return Ok(Presented::Done);
        }
        let back = self.flips.back();
        let held = &mut self.held[back];
        let holds = held.drawn.then_some(&held.holds);
        cpu::damage(holds, scene, &mut self.stale);
        self.blurred.spread(holds, scene, &mut self.stale);
        gpu.renderer.on(self.number);
        let image = self.scanout[back].image;
        let drawn = gpu.renderer.draw_image(image, scene, &self.stale, pixels);
        drawn.map_err(|e| failed("Vulkan", e))?;
        held.holds.copy_from(scene);
        held.drawn = true;
        gpu.fence = gpu.renderer.take_fence();
        gpu.fresh = gpu.fence.is_some();
        let commit = self.flips.picture(Source::Image(back), again);
        if gpu.fence.is_none() && gpu.renderer.waiting_on().is_some() {
            // A thread waits for the GPU; the commit waits for that.
            self.flips.draw(commit);
            self.want = false;
            return Ok(self.made(commit, Presented::Done));
        }
        if gpu.fence.is_none() {
            gpu.renderer.finish().map_err(|e| failed("Vulkan", e))?;
        }
        let shown = self.commit(gpu, card, kept, commit, true)?;
        Ok(self.made(commit, shown))
    }

    /// Numbers the picture just made, if it is on its way: it is told of as
    /// it is made, also while its commit waits for the GPU.
    fn made(&mut self, commit: Commit, shown: Presented) -> Presented {
        if shown == Presented::Done {
            self.composed = Some(commit.picture);
        }
        shown
    }

    /// Flips to what the commit shows, setting the mode first if that is due.
    /// `new` says the image was just drawn, which its fence goes with.
    pub fn commit(
        &mut self,
        gpu: &mut Gpu,
        card: &Card,
        kept: &[Pipe],
        commit: Commit,
        new: bool,
    ) -> io::Result<Presented> {
        let framebuffer = match commit.source {
            Source::Image(image) => Some(self.scanout[image].framebuffer),
            Source::Client { serial, .. } => self.direct.of(serial),
            Source::Kept => None,
        };
        if framebuffer.is_none() && commit.source != Source::Kept {
            self.flips.done_with(Some(commit.source));
            return Ok(Presented::Later);
        }
        let pipe = self.plan.pipe;
        let fence = gpu.fence.as_ref().filter(|_| new).map(AsFd::as_fd);
        let fence = fence
            .map(|f| f.as_raw_fd())
            .filter(|_| pipe.in_fence.is_some());
        if new && gpu.fence.is_some() && fence.is_none() {
            gpu.renderer.finish().map_err(|e| failed("Vulkan", e))?;
        }
        let mut flags = uapi::PAGE_FLIP_EVENT | uapi::ATOMIC_NONBLOCK;
        let setting = self.flips.modeset_due();
        let mut request: Request = match framebuffer {
            Some(framebuffer) if setting => {
                flags |= uapi::ATOMIC_ALLOW_MODESET;
                let others = plan::others(card, &[kept, &[pipe]].concat())?;
                self.modeset(framebuffer, fence, &others)
            }
            framebuffer => {
                let flip = framebuffer.map(|f| pipe.flip(f, fence));
                let mut request = flip.unwrap_or_default();
                if let Some(on) = self.vrr.change() {
                    pipe.vary(&mut request, on);
                    // Should the driver need a mode set for it, it may.
                    flags |= uapi::ATOMIC_ALLOW_MODESET;
                }
                request
            }
        };
        let cursor = self.tell_cursor(&mut request, setting);
        let token = u64::from(self.number) << 32 | u64::from(commit.picture);
        match card.commit(&request, flags, token) {
            Ok(()) => {
                self.cursor_told(cursor);
                self.went(commit);
                self.flips.committed(commit);
                if self.vrr.committed() {
                    let on = if self.vrr.on() { "on" } else { "off" };
                    crate::log!(Level::Info, "{}: VRR {on}", self.plan.name);
                }
                (self.want, self.refused) = (false, false);
                Ok(Presented::Done)
            }
            // The display was taken from us before we heard of the switch.
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                crate::log!(Level::Info, "the display is not ours just now");
                self.flips.done_with(Some(commit.source));
                self.flips.pause();
                Ok(Presented::Later)
            }
            // Another display's change is still under way.
            Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {
                crate::log!(Level::Debug, "{}: not yet", self.plan.name);
                // The image holds the picture already: it is shown next time.
                self.flips.done_with(Some(commit.source));
                (self.want, self.refused) = (true, true);
                Ok(Presented::Later)
            }
            Err(e) => {
                self.flips.done_with(Some(commit.source));
                if self.cursor_at_fault(card, request.clone(), cursor, flags, &e) {
                    return Ok(Presented::Later);
                }
                match commit.source {
                    Source::Client { serial, .. } => self.refused_directly(serial, &e),
                    Source::Image(_) | Source::Kept => {
                        self.refusal(card, kept, &request, (setting, flags), &e)
                    }
                }
                Ok(Presented::Later)
            }
        }
    }

    /// Sets this display's whole way, showing `framebuffer`.
    pub(super) fn modeset(
        &self,
        framebuffer: u32,
        fence: Option<i32>,
        others: &[Other],
    ) -> Request {
        let size = (self.size.w as u32, self.size.h as u32);
        let pipe = &self.plan.pipe;
        let mut request = pipe.modeset(self.mode_blob, size, framebuffer, fence, others);
        pipe.vary(&mut request, self.vrr.wanted());
        request
    }

    /// Leaves the display at its fixed rate for whoever shows on it next.
    pub fn fix_rate(&self, card: &Card) {
        if !self.vrr.on() || self.flips.paused() {
            return;
        }
        let mut request = Request::default();
        self.plan.pipe.vary(&mut request, false);
        if let Err(error) = card.commit(&request, uapi::ATOMIC_ALLOW_MODESET, 0) {
            crate::log!(Level::Debug, "{}: VRR stays on: {error}", self.plan.name);
        }
    }

    /// Lets the images go. The GPU is idle.
    pub fn remove(mut self, gpu: &mut Gpu, card: &Card) -> io::Result<()> {
        self.let_clients_go(card);
        if let Some(pointer) = self.pointer.take() {
            pointer.remove(card);
        }
        let left = gpu.renderer.forget(self.number);
        let freed = scanout::remove(&mut gpu.renderer, card, &self.scanout);
        // Nothing to do about a failure: closing the card frees it.
        let _ = card.destroy_blob(self.mode_blob);
        left.map_err(|e| failed("Vulkan", e))?;
        freed
    }
}
