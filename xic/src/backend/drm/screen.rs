//! One display being shown on: its images, which of them is on screen, and
//! the commits that flip between them.

use std::io;
use std::os::fd::OwnedFd;
use std::time::Duration;

use layout::{Rect, Size};

use super::atomic::{Other, Pipe, Request};
use super::card::Card;
use super::flips::{Commit, Flips, IMAGES, Source};
use super::plan::Plan;
use super::scanout::{self, Scanout};
use super::screens::Key;
use super::tearing::Tearing;
use super::tint::Tint;
use super::vrr::Vrr;
use crate::backend::nested::Presented;
use crate::config;
use crate::render::blur::Spread;
use crate::render::cpu::{self, Pixels};
use crate::render::scene::{Element, Scene};
use crate::render::vulkan::Renderer;

mod above;
mod commit;
mod direct;
mod leaving;
mod pointer;
mod refusal;
mod tint;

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
    /// The overlay plane, once something lay over a client scanned out, or
    /// its buffers could not be had.
    above: Option<pointer::Pointer>,
    above_tried: bool,
    /// What goes on it now, reused.
    over: Vec<Element>,
    /// A client over a scanned out one waits to hear of a refresh.
    awaited: bool,
    /// When the picture being made was asked for, or the commit without one.
    pub now: Duration,
    /// When the last flip happened.
    pub vblank: Option<Duration>,
    pub flips: Flips,
    pub vrr: Vrr,
    pub tint: Tint,
    pub tearing: Tearing,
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
        let tearing = Tearing::of(plan.tears);
        let tint = Tint::of(plan.colours);
        Ok(Screen {
            number,
            plan,
            size,
            mode_blob,
            scanout,
            held: Default::default(),
            direct: Default::default(),
            pointer,
            above: None,
            above_tried: false,
            over: Vec::new(),
            awaited: false,
            now: Duration::ZERO,
            vblank: None,
            flips: Flips::starting(base),
            vrr,
            tint,
            tearing,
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
        if !direct {
            self.composed_because(Some(direct::Why::Off));
        } else if let Some(shown) = self.directly(gpu, card, scene, again, pixels)? {
            return Ok(shown);
        }
        self.nothing_above();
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
        // Not waited for: the frame is made once the capture is done.
        if gpu.renderer.capturing() {
            return Ok(Presented::Later);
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

    /// Lets the images go. The GPU is idle.
    pub fn remove(mut self, gpu: &mut Gpu, card: &Card) -> io::Result<()> {
        self.let_clients_go(card);
        for small in [self.pointer.take(), self.above.take()] {
            small.into_iter().for_each(|s| s.remove(card));
        }
        let left = gpu.renderer.forget(self.number);
        let freed = scanout::remove(&mut gpu.renderer, card, &self.scanout);
        // Nothing to do about a failure: closing the card frees it.
        let _ = card.destroy_blob(self.mode_blob);
        left.map_err(|e| failed("Vulkan", e))?;
        freed
    }
}
