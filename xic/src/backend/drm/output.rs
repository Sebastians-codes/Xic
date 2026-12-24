//! Showing scenes on the card's displays: each connector with a display is a
//! screen of its own, flipping at its own rate; the GPU draws for one at a
//! time. Screens come and go with hotplugs.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::Duration;

use layout::{MonitorId, Size};

use super::card::Card;
use super::choose;
use super::plan::{self, Plan};
use super::screen::{Gpu, Screen, failed};
use super::screens::{self, Change, Key};
use super::uapi;
use super::vt::{self, Switch, Terminal};
use crate::backend::Event;
use crate::backend::clock::Clock;
use crate::backend::drm_node::DrmNode;
use crate::backend::gpu_heard::{self, Waiting};
use crate::backend::nested::Presented;
use crate::log::Level;
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;
use crate::render::vulkan::Renderer;
use crate::server::Lent;
use crate::surface::dmabuf::Offered;

mod capture;
mod flipped;
mod leaving;
mod pointer;
mod power;
mod recovery;
mod tint;

pub use power::Power;

/// How soon a refused commit is tried again, should nothing else wake us.
const RETRY: Duration = Duration::from_millis(2);

/// A display there is, as the loop tells of monitors.
#[derive(Debug, Clone)]
pub struct Shown {
    pub number: u32,
    pub connector: String,
    pub id: MonitorId,
    pub internal: bool,
    /// In its own pixels.
    pub size: Size,
    /// Millihertz.
    pub refresh: u64,
}

/// What a hotplug changed.
#[derive(Debug)]
pub enum Hotplug {
    Gone(u32),
    Here(Shown),
}

pub struct Drm {
    gpu: Gpu,
    card: Card,
    /// The terminal we see to ourselves, and with it who holds the display;
    /// without one, whoever gave us the card does both.
    terminal: Option<Terminal>,
    node: DrmNode,
    /// The one connector to show on, if only one.
    named: Option<String>,
    screens: Vec<Screen>,
    /// Where the next screen's picture numbers start.
    base: u32,
    /// A picture waits for the GPU to be done with another.
    blocked: bool,
    retry: Option<Duration>,
    /// The connectors whose displays take no commit, left alone for now.
    given_up: Vec<u32>,
    /// One was just given up: the screens are to be made anew without it.
    replug: bool,
    /// What happened to which monitor, until taken.
    heard: Vec<(u32, Event)>,
    /// Loans of clients' buffers by screens now gone, until taken.
    returned: Vec<Lent>,
    pub clock: Clock,
}

fn describe(screen: &Screen) -> Shown {
    Shown {
        number: screen.number,
        connector: screen.plan.name.clone(),
        id: screen.plan.id.clone(),
        internal: screen.plan.internal,
        size: screen.size,
        refresh: choose::millihertz(&screen.plan.mode),
    }
}

impl Drm {
    /// Takes the card's displays, drawing on the GPU that drives it; `kept` is
    /// where the renderer keeps what the driver compiled. `terminal` is the
    /// one we run on, if switching away from it is ours to see to; else the
    /// card holds the display already. `named` is the one connector wanted.
    pub fn new(
        (path, card, plans): (&Path, Card, Vec<Plan>),
        kept: Option<&Path>,
        terminal: Option<Terminal>,
        named: Option<&str>,
    ) -> io::Result<Self> {
        if terminal.is_some() {
            let master = card.master(true);
            master.map_err(|e| failed("another session holds the display", e))?;
            vt::mind_card(card.as_fd().as_raw_fd());
        }
        let node = DrmNode::of(path)?;
        let renderer = Renderer::keeping(Some(node), kept).map_err(|e| failed("Vulkan", e))?;
        crate::log!(Level::Info, "drawing on {}", renderer.description());
        let mut drm = Drm {
            gpu: Gpu {
                renderer,
                fence: None,
                fresh: false,
            },
            card,
            terminal,
            node,
            named: named.map(str::to_owned),
            screens: Vec::new(),
            base: 0,
            blocked: false,
            retry: None,
            given_up: Vec::new(),
            replug: false,
            heard: Vec::new(),
            returned: Vec::new(),
            clock: Clock::real(),
        };
        drm.change_to(plans)?;
        Ok(drm)
    }

    /// The displays there are.
    pub fn shown(&self) -> impl Iterator<Item = Shown> {
        self.screens.iter().map(describe)
    }

    pub fn numbers(&self) -> impl Iterator<Item = u32> {
        self.screens.iter().map(|s| s.number)
    }

    fn screen(&self, number: u32) -> Option<&Screen> {
        self.screens.iter().find(|s| s.number == number)
    }

    /// Makes the screens those of `plans`.
    fn change_to(&mut self, plans: Vec<Plan>) -> io::Result<Vec<Hotplug>> {
        let now: Vec<(u32, Key)> = self.screens.iter().map(|s| (s.number, s.key())).collect();
        let found: Vec<Key> = plans
            .iter()
            .map(|p| Key {
                connector: p.pipe.connector,
                mode: p.mode,
                id: p.id.clone(),
            })
            .collect();
        let mut changed = Vec::new();
        for change in screens::changes(&now, &found) {
            self.gpu
                .renderer
                .finish()
                .map_err(|e| failed("Vulkan", e))?;
            match change {
                Change::Remove(number) => {
                    self.remove(number)?;
                    changed.push(Hotplug::Gone(number));
                }
                Change::Add { number, found } => {
                    let plan = plans[found].clone();
                    self.base = self.base.wrapping_add(1 << 20);
                    let screen = Screen::new(number, plan, self.base, &mut self.gpu, &self.card)?;
                    let shown = describe(&screen);
                    crate::log!(
                        Level::Info,
                        "monitor {number} on {}: {} at {}x{}@{:.3}",
                        shown.connector,
                        shown.id,
                        shown.size.w,
                        shown.size.h,
                        shown.refresh as f64 / 1000.0
                    );
                    changed.push(Hotplug::Here(shown));
                    self.screens.push(screen);
                    self.screens.sort_by_key(|s| s.number);
                }
            }
        }
        if !changed.is_empty() {
            self.test();
        }
        Ok(changed)
    }

    fn remove(&mut self, number: u32) -> io::Result<()> {
        let Some(at) = self.screens.iter().position(|s| s.number == number) else {
            return Ok(());
        };
        let mut screen = self.screens.remove(at);
        crate::log!(
            Level::Info,
            "monitor {number} on {} is gone",
            screen.plan.name
        );
        if !screen.flips.paused() {
            let flags = uapi::ATOMIC_ALLOW_MODESET | uapi::ATOMIC_NONBLOCK;
            // Refused, the next mode set darkens it with what is not ours.
            if let Err(error) = self.card.commit(&screen.plan.pipe.off(), flags, 0) {
                crate::log!(Level::Debug, "{} stays lit: {error}", screen.plan.name);
            }
        }
        screen.flips.pause();
        screen.flips.take_returned(&mut self.returned);
        screen.remove(&mut self.gpu, &self.card)
    }

    /// Looks again at what is connected, as udev says that changed. While the
    /// display is another's, nothing: coming back looks again.
    pub fn hotplug(&mut self) -> io::Result<Vec<Hotplug>> {
        if self.paused() {
            return Ok(Vec::new());
        }
        let kept: Vec<choose::Feed> = self.screens.iter().map(|s| s.plan.feed).collect();
        let plans = plan::plans(&self.card, self.named.as_deref(), &kept, false)?;
        let plans = self.without_given_up(plans);
        self.change_to(plans)
    }

    /// The dmabuf formats and node clients may share.
    pub fn offer(&self) -> Option<(DrmNode, Vec<Offered>)> {
        self.gpu.renderer.client_formats()
    }

    /// Whether another picture of monitor `number` can be shown now.
    pub fn ready(&self, number: u32) -> bool {
        self.screen(number).is_some_and(|s| s.flips.ready())
    }

    /// Whether monitor `number` still waits for a picture asked of it.
    pub fn wanted(&self, number: u32) -> bool {
        self.screen(number).is_some_and(|s| s.want)
    }

    /// Every monitor may show something new.
    pub fn want_all(&mut self) {
        self.screens.iter_mut().for_each(|s| s.want = true);
    }

    /// Shows `scene` on monitor `number`, composed or, if `direct` allows,
    /// straight from a client's buffer; `again` asks to be told of its next
    /// refresh.
    pub fn present(
        &mut self,
        number: u32,
        scene: &Scene,
        (again, direct): (bool, bool),
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        if !self.settle()? {
            self.blocked = true;
            self.screens
                .iter_mut()
                .for_each(|s| s.want |= s.number == number);
            return Ok(Presented::Later);
        }
        let kept = self.kept(number);
        let Some(screen) = self.screens.iter_mut().find(|s| s.number == number) else {
            return Ok(Presented::Done);
        };
        let how = (again, direct);
        screen.now = self.clock.now();
        let shown = screen.present(&mut self.gpu, &self.card, &kept, scene, how, pixels)?;
        if shown == Presented::Later {
            screen.want = true;
        }
        self.heed()?;
        Ok(shown)
    }

    /// The number of the picture of monitor `number` committed since the last
    /// call.
    pub fn take_composed(&mut self, number: u32) -> Option<u32> {
        let screen = self.screens.iter_mut().find(|s| s.number == number)?;
        screen.composed.take()
    }

    /// When a refused commit, a cursor's own or one of colours is due; at once
    /// while a display is to be let go.
    pub fn due(&self) -> Option<Duration> {
        let now = self.replug.then_some(Duration::ZERO);
        let cursors = self.screens.iter().filter_map(Screen::small_due);
        let colours = self.screens.iter().filter_map(Screen::tint_due);
        now.or_else(|| self.retry.into_iter().chain(cursors).chain(colours).min())
    }

    /// Moves the loans of clients' buffers that are over into `into`.
    pub fn take_returned(&mut self, into: &mut Vec<Lent>) {
        into.append(&mut self.returned);
        for screen in &mut self.screens {
            screen.flips.take_returned(into);
        }
    }

    /// The fence of a frame just drawn, once: what that frame sampled is
    /// still being read until it signals.
    pub fn take_read_fence(&mut self) -> Option<BorrowedFd<'_>> {
        let fresh = std::mem::take(&mut self.gpu.fresh);
        self.gpu.fence.as_ref().filter(|_| fresh).map(AsFd::as_fd)
    }

    /// What the GPU took for the last picture it finished, once.
    pub fn take_drawn(&mut self) -> Option<Duration> {
        self.gpu.renderer.take_drawn()
    }

    pub fn reads_clients(&self) -> bool {
        self.gpu.renderer.reads_clients()
    }

    /// Whether a frame is reading clients' dmabufs with no fence to tell them
    /// when it is done.
    pub fn reading(&self) -> bool {
        self.gpu.renderer.waiting_on().is_some()
    }

    /// What to watch while the GPU is to be heard from; `deferred` says
    /// clients wait for dmabufs the frame reads.
    pub fn gpu_wait(&self, deferred: bool) -> Option<BorrowedFd<'_>> {
        if let Some(fence) = self.gpu.renderer.capture_wait() {
            return Some(fence);
        }
        let awaited = self.screens.iter().any(|s| s.flips.awaits_gpu());
        let watched = self.gpu.renderer.waiting_on();
        let wanted = gpu_heard::watched(Waiting {
            commit: awaited,
            blocked: self.blocked,
            copying: self.gpu.renderer.reads_clients(),
            deferred: deferred && watched.is_some(),
        });
        watched
            .or_else(|| self.gpu.fence.as_ref().map(AsFd::as_fd))
            .filter(|_| wanted)
    }

    /// The watched fence signalled.
    pub fn gpu_signalled(&mut self) -> io::Result<()> {
        if self.settle()? {
            self.blocked = false;
        }
        Ok(())
    }

    /// The card's descriptor, which turns readable when a flip is done.
    pub fn card(&self) -> BorrowedFd<'_> {
        self.card.as_fd()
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
        // Whoever shows next is given no cursor of ours, a fixed rate and neutral
        // colours.
        // Under logind the display is another's by the time we hear of it.
        if self.terminal.is_some() && !self.paused() {
            self.hear(0);
            self.quiet();
        }
        for screen in &mut self.screens {
            if let Some(picture) = screen.flips.pause() {
                let lost = Event::Discarded { picture };
                self.heard.push((screen.number, lost));
            }
            self.heard.push((screen.number, Event::Darkened));
        }
        if let Err(error) = self.gpu.renderer.finish() {
            crate::log!(Level::Warn, "Vulkan: {error}");
        }
        if self.terminal.is_some()
            && let Err(error) = self.card.master(false)
        {
            crate::log!(Level::Warn, "the display could not be given up: {error}");
        }
        crate::log!(Level::Info, "paused");
    }

    /// The display is ours again: each screen's next picture sets its mode
    /// anew.
    pub fn resume(&mut self) {
        self.given_up.clear();
        for screen in &mut self.screens {
            screen.flips.resume();
            screen.vrr.resume();
            screen.tint.doubt();
            screen.resume_small();
            screen.tearing.resume();
            screen.want = true;
        }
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
        self.screens.iter().any(|s| s.flips.paused())
    }

    /// What happened since the last call.
    pub fn take_events(&mut self, into: &mut Vec<(u32, Event)>) {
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
        self.let_go();
    }
}
