//! Showing scenes on the connector: the GPU draws what changed into the image
//! that is not on screen, an atomic commit flips to it, and the flip's event
//! paces what comes next.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::Duration;

use layout::{Rect, Size};
use wire::proto::wp_presentation_feedback::kind;

use super::XRGB8888;
use super::atomic::Request;
use super::card::Card;
use super::choose;
use super::events;
use super::flips::{Commit, Flips, IMAGES};
use super::plan::{self, Plan};
use super::uapi;
use super::vt::{self, Switch, Terminal};
use crate::backend::Event;
use crate::backend::clock::Clock;
use crate::backend::drm_node::DrmNode;
use crate::backend::nested::Presented;
use crate::log::Level;
use crate::render::cpu::{self, Pixels};
use crate::render::scene::Scene;
use crate::render::vulkan::Renderer;
use crate::surface::dmabuf::Offered;

/// A scanout image: its framebuffer and what was last drawn into it.
#[derive(Default)]
struct Image {
    framebuffer: u32,
    holds: Scene,
    drawn: bool,
}

pub struct Drm {
    renderer: Renderer,
    card: Card,
    /// The terminal we see to ourselves, and with it who holds the display;
    /// without one, whoever gave us the card does both.
    terminal: Option<Terminal>,
    node: DrmNode,
    plan: Plan,
    mode_blob: u32,
    size: Size,
    images: [Image; IMAGES],
    flips: Flips,
    /// The fence of the last frame, and whether what it reads is yet to be
    /// told of it.
    fence: Option<OwnedFd>,
    fresh: bool,
    composed: Option<u32>,
    /// What happened, until taken.
    heard: Vec<Event>,
    /// Reused for every frame: what changed on screen, and in one image.
    changed: Vec<Rect>,
    stale: Vec<Rect>,
    pub clock: Clock,
}

fn failed(what: &str, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{what}: {error}"))
}

impl Drm {
    /// Takes the card's display, drawing on the GPU that drives it; `kept` is
    /// where the renderer keeps what the driver compiled. `terminal` is the
    /// one we run on, if switching away from it is ours to see to; else the
    /// card holds the display already.
    pub fn new(
        (path, card, plan): (&Path, Card, Plan),
        kept: Option<&Path>,
        terminal: Option<Terminal>,
    ) -> io::Result<Self> {
        if terminal.is_some() {
            let master = card.master(true);
            master.map_err(|e| failed("another session holds the display", e))?;
            vt::mind_card(card.as_fd().as_raw_fd());
        }
        let node = DrmNode::of(path)?;
        let mut renderer = Renderer::keeping(Some(node), kept).map_err(|e| failed("Vulkan", e))?;
        let size = Size {
            w: plan.mode.hdisplay.into(),
            h: plan.mode.vdisplay.into(),
        };
        let mut modifiers = renderer.modifiers();
        modifiers.retain(|m| plan.modifiers.contains(m));
        if modifiers.is_empty() {
            let why = "the display and the GPU share no image layout";
            return Err(io::Error::other(why));
        }
        let mut images: [Image; IMAGES] = Default::default();
        for image in &mut images {
            let shared = renderer.share(size, &modifiers);
            let export = shared.map_err(|e| failed("Vulkan", e))?;
            let added = card.add_framebuffer(size, XRGB8888, &export);
            image.framebuffer = added.map_err(|e| failed("a framebuffer", e))?;
        }
        let mode_blob = card.create_blob(&plan.mode.bytes())?;
        crate::log!(
            Level::Info,
            "showing on {} at {}x{}@{:.3}, drawing on {}",
            plan.name,
            size.w,
            size.h,
            choose::millihertz(&plan.mode) as f64 / 1000.0,
            renderer.description()
        );
        Ok(Drm {
            renderer,
            card,
            terminal,
            node,
            plan,
            mode_blob,
            size,
            images,
            flips: Flips::new(),
            fence: None,
            fresh: false,
            composed: None,
            heard: Vec::new(),
            changed: Vec::new(),
            stale: Vec::new(),
            clock: Clock::real(),
        })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// The dmabuf formats and node clients may share.
    pub fn offer(&self) -> Option<(DrmNode, Vec<Offered>)> {
        self.renderer.client_formats()
    }

    pub fn ready(&self) -> bool {
        self.flips.ready()
    }

    /// Makes a picture of `scene` and shows it; `again` asks to be told of
    /// the next refresh.
    pub fn present(
        &mut self,
        scene: &Scene,
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        let drawing = self.renderer.busy().map_err(|e| failed("Vulkan", e))?;
        if drawing || !self.flips.ready() || scene.size != self.size {
            return Ok(Presented::Later);
        }
        let front = self.flips.front();
        let shown = front.map(|i| &self.images[i].holds);
        cpu::damage(shown, scene, &mut self.changed);
        if let Some(front) = front.filter(|_| self.changed.is_empty()) {
            // The same picture once more tells of the next refresh.
            if again {
                let commit = self.flips.picture(front, again);
                self.commit(commit, false)?;
            }
            return Ok(Presented::Done);
        }
        let back = self.flips.back();
        let image = &mut self.images[back];
        let holds = image.drawn.then_some(&image.holds);
        cpu::damage(holds, scene, &mut self.stale);
        let drawn = self.renderer.draw_image(back, scene, &self.stale, pixels);
        drawn.map_err(|e| failed("Vulkan", e))?;
        image.holds.copy_from(scene);
        image.drawn = true;
        self.fence = self.renderer.take_fence();
        self.fresh = self.fence.is_some();
        let commit = self.flips.picture(back, again);
        if self.fence.is_none() && self.renderer.waiting_on().is_some() {
            // A thread waits for the GPU; the commit waits for that.
            self.flips.draw(commit);
            return Ok(Presented::Done);
        }
        if self.fence.is_none() {
            self.renderer.finish().map_err(|e| failed("Vulkan", e))?;
        }
        self.commit(commit, true)?;
        Ok(Presented::Done)
    }

    /// Flips to the commit's image, setting the mode first if that is due.
    /// `new` says the image was just drawn, which its fence goes with.
    fn commit(&mut self, commit: Commit, new: bool) -> io::Result<()> {
        let framebuffer = self.images[commit.image].framebuffer;
        let fence = self.fence.as_ref().filter(|_| new).map(AsRawFd::as_raw_fd);
        let fence = fence.filter(|_| self.plan.pipe.in_fence.is_some());
        if new && self.fence.is_some() && fence.is_none() {
            self.renderer.finish().map_err(|e| failed("Vulkan", e))?;
        }
        let mut flags = uapi::PAGE_FLIP_EVENT | uapi::ATOMIC_NONBLOCK;
        let pipe = self.plan.pipe;
        let request: Request = match self.flips.modeset_due() {
            true => {
                flags |= uapi::ATOMIC_ALLOW_MODESET;
                let others = plan::others(&self.card, &pipe)?;
                let size = (self.size.w as u32, self.size.h as u32);
                pipe.modeset(self.mode_blob, size, framebuffer, fence, &others)
            }
            false => pipe.flip(framebuffer, fence),
        };
        match self.card.commit(&request, flags, commit.picture.into()) {
            Ok(()) => {
                self.flips.committed(commit);
                self.composed = Some(commit.picture);
                Ok(())
            }
            // The display was taken from us before we heard of the switch.
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                crate::log!(Level::Info, "the display is not ours just now");
                self.flips.pause();
                Ok(())
            }
            Err(e) => Err(failed("a commit was refused", e)),
        }
    }

    /// The number of the picture committed since the last call.
    pub fn take_composed(&mut self) -> Option<u32> {
        self.composed.take()
    }

    /// The fence of a frame just drawn, once: what that frame sampled is
    /// still being read until it signals.
    pub fn take_read_fence(&mut self) -> Option<BorrowedFd<'_>> {
        let fresh = std::mem::take(&mut self.fresh);
        self.fence.as_ref().filter(|_| fresh).map(AsFd::as_fd)
    }

    pub fn reads_clients(&self) -> bool {
        self.renderer.reads_clients()
    }

    /// Whether a frame is reading clients' dmabufs with no fence to tell them
    /// when it is done.
    pub fn reading(&self) -> bool {
        self.renderer.waiting_on().is_some()
    }

    /// What to watch while the GPU is to be heard from.
    pub fn gpu_wait(&self) -> Option<BorrowedFd<'_>> {
        let wanted = self.flips.awaits_gpu() || self.renderer.reads_clients();
        let watched = self.renderer.waiting_on();
        watched
            .or_else(|| self.fence.as_ref().map(AsFd::as_fd))
            .filter(|_| wanted)
    }

    /// The watched fence signalled.
    pub fn gpu_signalled(&mut self) -> io::Result<()> {
        let busy = self.renderer.busy().map_err(|e| failed("Vulkan", e))?;
        match (!busy).then(|| self.flips.drawn()).flatten() {
            Some(commit) => self.commit(commit, false),
            None => Ok(()),
        }
    }

    /// The card's descriptor, which turns readable when a flip is done.
    pub fn card(&self) -> BorrowedFd<'_> {
        self.card.as_fd()
    }

    /// The card has something to say.
    pub fn read(&mut self) -> io::Result<()> {
        let mut buffer = [0; 1024];
        let refresh = choose::refresh_ns(&self.plan.mode);
        for flip in events::flips(self.card.read(&mut buffer)?) {
            let Some(commit) = self.flips.flipped(flip.token as u32) else {
                continue;
            };
            self.heard.push(Event::Presented {
                picture: commit.picture,
                at: flip.at,
                refresh,
                sequence: flip.sequence.into(),
                flags: kind::VSYNC | kind::HW_CLOCK | kind::HW_COMPLETION,
            });
            if commit.again {
                self.heard.push(Event::Frame);
            }
        }
        Ok(())
    }

    /// What turns readable when a switch of terminals is asked for.
    pub fn terminal(&self) -> Option<BorrowedFd<'_>> {
        self.terminal.as_ref().map(AsFd::as_fd)
    }

    /// Does what the terminal asked; true if the display is ours anew, and
    /// everything is to be drawn.
    pub fn switch(&mut self) -> io::Result<bool> {
        let mut anew = false;
        while let Some(asked) = self
            .terminal
            .as_ref()
            .map(Terminal::read)
            .transpose()?
            .flatten()
        {
            match asked {
                Switch::Release => {
                    self.pause();
                    if let Some(terminal) = &self.terminal {
                        terminal.released()?;
                    }
                    anew = false;
                }
                Switch::Acquire => {
                    if let Some(terminal) = &self.terminal {
                        terminal.acquired()?;
                    }
                    match self.card.master(true) {
                        Ok(()) => {
                            self.resume();
                            anew = true;
                        }
                        Err(e) => crate::log!(Level::Error, "the display was not given back: {e}"),
                    }
                }
            }
        }
        Ok(anew)
    }

    /// Stops drawing and gives up the display.
    pub fn pause(&mut self) {
        if let Some(picture) = self.flips.pause() {
            self.heard.push(Event::Discarded { picture });
        }
        if let Err(error) = self.renderer.finish() {
            crate::log!(Level::Warn, "Vulkan: {error}");
        }
        if self.terminal.is_some()
            && let Err(error) = self.card.master(false)
        {
            crate::log!(Level::Warn, "the display could not be given up: {error}");
        }
        crate::log!(Level::Info, "paused");
    }

    /// The display is ours again: the next picture sets the mode anew.
    pub fn resume(&mut self) {
        self.flips.resume();
        crate::log!(Level::Info, "resumed");
    }

    /// The card's device.
    pub fn node(&self) -> DrmNode {
        self.node
    }

    /// The display is ours again, through a new descriptor of the card.
    pub fn regained(&mut self, descriptor: OwnedFd) -> io::Result<()> {
        self.card = Card::given(descriptor)?;
        self.card.use_atomic()?;
        self.resume();
        Ok(())
    }

    pub fn paused(&self) -> bool {
        self.flips.paused()
    }

    /// What happened since the last call.
    pub fn take_events(&mut self, into: &mut Vec<Event>) {
        into.append(&mut self.heard);
    }

    pub fn has_events(&self) -> bool {
        !self.heard.is_empty()
    }

    pub fn now(&self) -> Duration {
        self.clock.now()
    }
}

impl Drop for Drm {
    fn drop(&mut self) {
        if let Err(error) = self.renderer.finish() {
            crate::log!(Level::Warn, "Vulkan: {error}");
        }
        // Nothing to do about failures while going away: closing the card
        // frees all of it.
        for image in &self.images {
            let _ = self.card.remove_framebuffer(image.framebuffer);
        }
        let _ = self.card.destroy_blob(self.mode_blob);
        if self.terminal.is_some() {
            let _ = self.card.master(false);
            vt::mind_card(-1);
        }
        // Only now: the console shows itself once nobody holds the display.
        self.terminal = None;
    }
}
