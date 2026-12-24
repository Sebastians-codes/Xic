//! Waiting, after a refresh, for the clients it told to draw. A display takes
//! one picture a refresh: made before they have all committed, it leaves the
//! later ones waiting for the refresh after, and so at half the rate. The
//! wait ends in time to make the picture for the same refresh all the same.
//! Who was told is the surfaces' to know; this is until when, per monitor.

use std::time::Duration;

use super::{Backend, EventLoop};
use crate::log::Level;
use crate::server::Shown;

mod drawing;
mod newest;

/// What the kernel is given to flip in, before a refresh.
const FLIP: Duration = Duration::from_millis(2);

/// From one refresh to the next, at `millihertz`.
fn period(millihertz: i32) -> Duration {
    Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz.max(1) as u32))
}

#[derive(Debug, Default)]
pub(super) struct Told {
    /// By monitor number, until when its clients are waited for.
    until: Vec<(u32, Duration)>,
    /// By monitor number, when its flip was done, until the refresh it tells
    /// of has been seen to.
    flipped: Vec<(u32, Duration)>,
    /// The earliest of those a picture is being held back to.
    holding: Option<Duration>,
    /// Of games that draw faster than their monitor refreshes.
    newest: newest::Newests,
    /// How long pictures take to make.
    drawing: drawing::Drawing,
    /// What the CPU did for the latest.
    cpu: Duration,
}

impl Told {
    /// A flip of monitor `number` was done at `at`.
    pub(super) fn flipped(&mut self, number: u32, at: Duration) {
        self.flipped.retain(|&(n, _)| n != number);
        self.flipped.push((number, at));
    }

    /// Before the monitors are looked at anew.
    pub(super) fn look(&mut self) {
        self.holding = None;
    }

    /// A picture is held back until then.
    fn hold(&mut self, until: Duration) {
        self.holding = Some(self.holding.map_or(until, |at| at.min(until)));
    }

    /// When a picture held back is to be made after all.
    pub(super) fn due(&self) -> Option<Duration> {
        self.holding
    }
}

impl EventLoop {
    /// A refresh of monitor `number` told clients to draw. A host's window
    /// takes pictures as they come, and needs no wait.
    pub(super) fn await_told(&mut self, number: u32) {
        let now = self.server.shared.now;
        self.told.until.retain(|&(n, at)| n != number && at > now);
        let Some(monitor) = self.desktop.monitor(number) else {
            return;
        };
        // Counted from the flip, as the next refresh is: heard of late, the
        // picture has no more time for that.
        let found = self.told.flipped.iter().position(|&(n, _)| n == number);
        let flipped = found.map_or(now, |at| self.told.flipped.swap_remove(at).1);
        let period = period(monitor.refresh());
        let kept = self.told.drawing.kept(number, period);
        let until = flipped + period.saturating_sub(kept);
        let waits = !matches!(self.backend, Backend::Nested(_)) && until > now;
        if waits && self.server.awaited(self.beat(number)) {
            self.told.until.push((number, until));
        }
    }

    /// Making a picture took the CPU `cpu`, and the GPU `gpu` for the last one
    /// it has finished, if any since this was last said.
    pub fn drew(&mut self, cpu: Duration, gpu: Option<Duration>) {
        let before = std::mem::replace(&mut self.told.cpu, cpu);
        if let Some(gpu) = gpu {
            self.told.drawing.learn(before + gpu);
        }
    }

    /// Picture `picture` of monitor `number` was made.
    pub(super) fn picture_made(&mut self, number: u32, picture: u32) {
        let now = self.server.shared.now;
        self.told.drawing.made(number, picture, now);
        self.newest_made(number);
    }

    /// The display showed it.
    pub(super) fn picture_shown(&mut self, number: u32, picture: u32, shown: Shown) {
        self.newest_shown(number, shown);
        if self.told.drawing.shown(number, picture, shown) {
            crate::log!(Level::Debug, "monitor {number}: {:?}", self.told.drawing);
        }
    }

    /// Whether a picture of monitor `number` waits for those it told to draw.
    /// Never under a fullscreen window: a game's picture goes out as ever,
    /// torn or at a rate of its own too, or waits for its newest frame
    /// (`told/newest.rs`). Nor while a screenshot is picked: the frozen picture
    /// holds nothing a client draws.
    pub fn holds_back(&mut self, number: u32) -> bool {
        if let Some(until) = self.awaits_newer(number) {
            self.told.hold(until);
            return true;
        }
        let now = self.server.shared.now;
        let found = self.told.until.iter().find(|&&(n, _)| n == number);
        let Some(&(_, until)) = found.filter(|&&(_, at)| at > now) else {
            return false;
        };
        let monitor = self.desktop.monitor(number);
        let covered = monitor.is_some_and(|m| self.desktop.covers_top(m.connector()));
        let held = !covered && !self.desktop.picking() && self.server.awaited(self.beat(number));
        if held {
            self.told.hold(until);
        }
        held
    }

    /// When a held picture is due.
    pub fn held_due(&self) -> Option<Duration> {
        let now = self.server.shared.now;
        // One gone by was looked at, or its picture waits for something else.
        self.told.due().filter(|&at| at > now)
    }
}

#[cfg(test)]
mod tests;
