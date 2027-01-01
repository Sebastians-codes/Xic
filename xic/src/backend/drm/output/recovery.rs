//! Committing what the GPU drew, and what is done about a display whose
//! commits the kernel refuses: tried again with a mode set, then in its usual
//! mode if the user chose it another, and in the end left alone, as long as
//! another shows; at a device message it may be tried again (`looks.rs`).
//! With none that does, that is the end.

use std::io;
use std::time::Duration;

use super::{Drm, RETRY};
use crate::backend::Event;
use crate::backend::drm::atomic::{Pipe, Request};
use crate::backend::drm::hopeless::{self, Display, Verdict};
use crate::backend::drm::lit;
use crate::backend::drm::plan::{self, Plan};
use crate::backend::drm::screen::{Screen, failed, named};
use crate::backend::drm::uapi;
use crate::backend::nested::Presented;
use crate::log::Level;

impl Drm {
    /// The ways of the displays already set, but for monitor `number`: what a
    /// mode set of that one leaves as it is. Empty, at no cost, where it has
    /// its mode.
    pub(super) fn kept(&self, number: u32) -> Vec<Pipe> {
        let setting = self.screen(number).is_some_and(|s| s.flips.modeset_due());
        if !setting {
            return Vec::new();
        }
        let all = self.screens.iter();
        let all = all.map(|s| (s.number, s.flips.modeset_due(), s.plan.pipe));
        lit::standing(all, number)
    }

    /// Commits what the GPU has finished drawing; false while it draws a
    /// frame. A capture on its way holds up only what is to be composed: a
    /// client's buffer can still be scanned out.
    pub(super) fn settle(&mut self) -> io::Result<bool> {
        let busy = self.gpu.renderer.busy().map_err(|e| failed("Vulkan", e))?;
        if busy && !self.gpu.renderer.capturing() {
            return Ok(false);
        }
        for at in 0..self.screens.len() {
            let Some(commit) = self.screens[at].flips.drawn() else {
                continue;
            };
            // Those committed a moment ago are set by now.
            let kept = self.kept(self.screens[at].number);
            let now = self.clock.now();
            let screen = &mut self.screens[at];
            screen.now = now;
            let shown = screen.commit(&mut self.gpu, &self.card, &kept, commit, false)?;
            if shown == Presented::Later {
                // It was told of as it was drawn.
                let lost = Event::Discarded {
                    picture: commit.picture,
                };
                self.heard.push((screen.number, lost));
            }
        }
        self.heed()?;
        Ok(true)
    }

    /// Sees to what the last commits were refused.
    pub(super) fn heed(&mut self) -> io::Result<()> {
        self.arm();
        if !self.screens.iter().any(|s| s.flips.hopeless()) {
            return Ok(());
        }
        let seen = |s: &Screen| Display {
            hopeless: s.flips.hopeless(),
            chosen: s.plan.chosen(),
        };
        for screen in &self.screens {
            let connector = screen.plan.pipe.connector;
            match hopeless::judge(seen(screen), self.screens.iter().map(seen)) {
                Verdict::Fine => {}
                Verdict::End => {
                    return Err(failed("no display takes a picture", "commits are refused"));
                }
                Verdict::Back => {
                    let mode = (connector, screen.plan.mode);
                    if !self.wanted.refused.contains(&mode) {
                        crate::log!(Level::Error, "back to its usual mode: {}", screen.way());
                        self.wanted.refused.push(mode);
                        self.replug = true;
                    }
                }
                Verdict::Leave if self.given_up.holds(connector) => {}
                Verdict::Leave => {
                    crate::log!(Level::Error, "giving up on {}", screen.way());
                    self.given_up.give_up(connector);
                    self.replug = true;
                }
            }
        }
        Ok(())
    }

    /// Sets the time of the next try for what was refused.
    fn arm(&mut self) {
        let now = self.clock.now();
        let busy = self.screens.iter().any(|s| s.refused);
        let busy = busy.then(|| now.saturating_add(RETRY));
        let held = self.held(now);
        if let Some(next) = busy.into_iter().chain(held).min() {
            self.retry = Some(next);
        }
    }

    /// The first time a screen held back by a refused commit is let go.
    fn held(&mut self, now: Duration) -> Option<Duration> {
        let screens = self.screens.iter_mut();
        screens.filter_map(|s| s.flips.held_until(now)).min()
    }

    /// The time of a try may have come: lets go what waited for it.
    pub fn retried(&mut self) {
        let now = self.clock.now();
        if self.retry.is_some_and(|at| at <= now) {
            self.screens.iter_mut().for_each(|s| s.flips.release(now));
            // Others may be held still.
            self.retry = self.held(now);
        }
    }

    /// Whether the screens are to be made anew, as one was given up; once.
    pub fn take_replug(&mut self) -> bool {
        std::mem::take(&mut self.replug)
    }

    /// `plans` without the displays given up. One unplugged meanwhile is
    /// forgotten, to be tried anew when it comes back.
    pub(super) fn without_given_up(&mut self, mut plans: Vec<Plan>) -> Vec<Plan> {
        let connected: Vec<u32> = plans.iter().map(|p| p.pipe.connector).collect();
        self.given_up.looked(&connected);
        plans.retain(|p| !self.given_up.holds(p.pipe.connector));
        plans
    }

    /// Lets back each display given up that the kernel would now take a mode
    /// set of: it may have been switched off and on since, or been ready
    /// late. Only asked, so a refusal changes nothing on any display.
    pub(super) fn try_given_up(&mut self, plans: &[Plan]) -> io::Result<()> {
        for plan in plans {
            let connector = plan.pipe.connector;
            if !self.given_up.may_try(connector) {
                continue;
            }
            let finished = self.gpu.renderer.finish();
            finished.map_err(|e| failed("Vulkan", e))?;
            // The number is no screen's: this one is never shown.
            let taken = self.make(u32::MAX, plan).and_then(|screen| {
                let taken = self.would_take(&screen);
                screen.remove(&mut self.gpu, &self.card)?;
                taken
            });
            let name = &plan.name;
            match taken {
                Ok(()) => {
                    crate::log!(Level::Info, "{name}: tried once more");
                    self.given_up.let_back(connector);
                }
                Err(error) => crate::log!(Level::Info, "{name}: still not taken: {error}"),
            }
        }
        Ok(())
    }

    /// Asks the kernel, changing nothing, whether the mode sets due can all
    /// stand at once; a plan it would refuse is in the log before any picture.
    pub(super) fn test(&self) {
        let due = || self.screens.iter().filter(|s| s.flips.modeset_due());
        if self.paused() || due().next().is_none() {
            return;
        }
        let all: Vec<Pipe> = self.screens.iter().map(|s| s.plan.pipe).collect();
        match self.try_modesets(due(), &all, false) {
            Ok(()) => {
                crate::log!(Level::Info, "the mode sets pass the kernel's test");
                self.test_varying(&all);
            }
            Err((error, _)) if error.raw_os_error() == Some(libc::EACCES) => {
                crate::log!(Level::Debug, "no test of the mode sets: {error}");
            }
            Err((error, request)) => {
                self.explain(&error, &request);
                for screen in due() {
                    let mut kept = self.kept(screen.number);
                    kept.push(screen.plan.pipe);
                    match self.try_modesets(std::iter::once(screen), &kept, false) {
                        Ok(()) => crate::log!(Level::Warn, "{}: passes alone", screen.way()),
                        Err((error, request)) => {
                            crate::log!(Level::Warn, "{}: alone: {error}", screen.way());
                            self.explain(&error, &request);
                        }
                    }
                }
            }
        }
    }

    /// Asks the kernel, changing nothing, whether `screen`, made for a display
    /// that shows in another mode, could take its place.
    pub(super) fn would_take(&self, screen: &Screen) -> io::Result<()> {
        // It has the way of the one it is to follow, or one no screen has.
        let mut all: Vec<Pipe> = self.screens.iter().map(|s| s.plan.pipe).collect();
        all.push(screen.plan.pipe);
        match self.try_modesets(std::iter::once(screen), &all, false) {
            // No answer to the question: the display was just taken from us,
            // or a flip is on its way.
            Err((e, _)) if matches!(e.raw_os_error(), Some(libc::EACCES | libc::EBUSY)) => Ok(()),
            Err((error, request)) => {
                self.explain(&error, &request);
                Err(error)
            }
            Ok(()) => Ok(()),
        }
    }

    /// The same with the refresh rate let vary where a display can, for the
    /// log to say whether this one's driver takes that.
    fn test_varying(&self, all: &[Pipe]) {
        let able = || {
            let screens = self.screens.iter();
            screens.filter(|s| s.flips.modeset_due() && s.plan.vrr_capable)
        };
        let names: Vec<&str> = able().map(|s| s.plan.name.as_str()).collect();
        if names.is_empty() {
            return;
        }
        let names = names.join(", ");
        match self.try_modesets(able(), all, true) {
            Ok(()) => crate::log!(Level::Info, "{names}: VRR passes the kernel's test"),
            Err((error, request)) => {
                crate::log!(Level::Warn, "{names}: with VRR on:");
                self.explain(&error, &request);
            }
        }
    }

    fn explain(&self, error: &io::Error, request: &Request) {
        let ways: Vec<String> = self.screens.iter().map(Screen::way).collect();
        crate::log!(
            Level::Warn,
            "the kernel would refuse a mode set: {error}; flags {}; {}; request {request}",
            named(uapi::ATOMIC_TEST_ONLY | uapi::ATOMIC_ALLOW_MODESET),
            ways.join(", ")
        );
    }

    /// The mode sets of `screens` in one request that darkens all but
    /// `keep`, only tested; `vary` lets their refresh rates vary.
    fn try_modesets<'a>(
        &self,
        screens: impl Iterator<Item = &'a Screen>,
        keep: &[Pipe],
        vary: bool,
    ) -> Result<(), (io::Error, Request)> {
        let others = plan::others(&self.card, keep).map_err(|e| (e, Request::default()))?;
        let mut request = Request::dark(&others);
        for screen in screens {
            request.add(screen.modeset(screen.first_framebuffer(), None, &[]));
            if vary {
                screen.plan.pipe.vary(&mut request, true);
            }
        }
        let flags = uapi::ATOMIC_TEST_ONLY | uapi::ATOMIC_ALLOW_MODESET;
        let tested = self.card.commit(&request, flags, 0);
        tested.map_err(|e| (e, request))
    }
}
