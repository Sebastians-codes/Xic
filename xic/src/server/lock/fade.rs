//! The cover as it comes and goes: once the locker has drawn it, it fades in
//! over what was on the screen, and out from over the desktop once that is
//! unlocked. The keys and the pointer are the locker's from the moment it
//! asks, and it hears that the screen is locked only once nothing else shows;
//! what goes after that is a picture, over windows that are in use again.

use std::time::Duration;

use layout::Rect;

use super::Lock;
use crate::config;
use crate::desktop::fades::eased;
use crate::render::scene::{Content, Element};
use crate::server::{Cx, Server};

/// How a cover that takes its time is under way.
#[derive(Debug, Default)]
pub(super) struct LockFade {
    /// How long it takes to come, or to go. Zero: no time.
    duration: Duration,
    step: Option<Step>,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// The locker is yet to draw. It is waited for no longer than until then.
    Awaited(Duration),
    /// The cover comes, since then.
    Coming(Duration),
    /// It goes, since then, from as much of it as there was.
    Going(Duration, f32),
}

impl Lock {
    /// The screen was covered at `now` for a locker that has drawn nothing.
    pub fn awaited(&mut self, now: Duration) {
        let until = now.saturating_add(config::LOCK_WAIT);
        self.fade.step = (!self.fade.duration.is_zero()).then_some(Step::Awaited(until));
    }

    /// What was on the screen as the lock was asked for can still be seen.
    pub fn over_desktop(&self) -> bool {
        let coming = matches!(self.fade.step, Some(Step::Awaited(_) | Step::Coming(_)));
        self.covered && !self.taken_over && coming
    }

    /// How much of the cover shows at `now`, 0 to 1, while it comes or goes.
    pub fn fading(&self, now: Duration) -> Option<f32> {
        let shown = |since| eased(since, self.fade.duration, now);
        self.fade.step.map(|step| match step {
            Step::Awaited(_) => 0.0,
            Step::Coming(since) => shown(since),
            Step::Going(since, from) => from * (1.0 - shown(since)),
        })
    }

    fn going(&self) -> bool {
        matches!(self.fade.step, Some(Step::Going(..)))
    }

    /// It is there, or not, with nothing in between.
    pub(super) fn settled(&mut self) {
        self.fade.step = None;
    }
}

impl Cx<'_> {
    /// Lock `lock` of this client's ended as it should: what covered the
    /// screen is kept to go.
    pub fn uncover(&mut self, lock: u32) {
        let (now, blur) = (self.shared.now, self.shared.effects.blur());
        let from = self.shared.lock.fading(now).unwrap_or(1.0);
        self.shared.lock.settled();
        if self.shared.lock.fade.duration.is_zero() {
            return;
        }
        let its = self.resources.lock_surfaces.iter();
        let its = its.filter(|l| l.lock == lock);
        let covers: Vec<_> = its.map(|l| (l.output, l.surface)).collect();
        for (output, surface) in covers {
            let remains = &mut self.shared.remains;
            remains.keep_cover(self.resources, (self.client, output), surface, blur);
        }
        self.shared.lock.fade.step = Some(Step::Going(now, from));
    }
}

impl Server {
    /// Whether the locker has drawn a cover for every monitor.
    fn covers_drawn(&self) -> bool {
        self.shared.outputs.iter().all(|o| {
            self.lock_surfaces().any(|(id, l)| {
                let surfaces = self.client(id).map(|c| &c.resources.surfaces);
                let surface = surfaces.and_then(|s| s.get(l.surface));
                l.output == o.global && surface.is_some_and(|s| s.current.buffer.is_some())
            })
        })
    }

    /// Takes the cover on from one step to the next as time passes; it is to
    /// take `duration` from now on.
    pub fn settle_cover(&mut self, duration: Duration) {
        let now = self.shared.now;
        self.shared.lock.fade.duration = duration;
        let over = |since: Duration| now.saturating_sub(since) >= duration;
        // With every display off there is nothing to see, nor a frame to
        // take it on.
        let dark = self.shared.outputs.iter().all(|o| o.dark);
        let next = match self.shared.lock.fade.step {
            None => None,
            Some(_) if dark || duration.is_zero() => None,
            Some(Step::Awaited(until)) if now >= until || self.covers_drawn() => {
                Some(Step::Coming(now))
            }
            Some(Step::Coming(since) | Step::Going(since, _)) if over(since) => None,
            step => step,
        };
        let ended = next.is_none() && self.shared.lock.fade.step.is_some();
        self.shared.lock.fade.step = next;
        self.shared.changed |= ended;
        if !self.shared.lock.going() {
            self.forget_covers();
        }
    }

    /// Whether the cover is on its way, so that frames are needed.
    pub fn cover_moving(&self) -> bool {
        self.shared.lock.fade.step.is_some()
    }

    /// How much of the cover is to show, while it comes or goes.
    pub fn cover_fading(&self) -> Option<f32> {
        self.shared.lock.fading(self.shared.now)
    }

    /// Appends what is over the desktop on the monitor of registry name
    /// `output`, lying at `bounds`, while the cover comes or goes.
    pub fn compose_cover(&self, output: u32, bounds: Rect, out: &mut Vec<Element>) {
        if self.shared.lock.going() {
            return self.compose_kept_cover(output, bounds.loc, out);
        }
        let from = out.len();
        self.compose_lock(output, bounds, out);
        // Nothing drawn in time: the blank comes instead.
        if out.len() == from {
            out.push(Element::new(Content::Fill, bounds, config::LOCK_BLANK));
        }
    }
}
