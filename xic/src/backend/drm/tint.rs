//! How warm a display's white is: the table its CRTC puts every colour
//! through (`GAMMA_LUT`), told with whatever is committed next or by a commit
//! of its own. A change glides there in steps; then nothing is due. Where a
//! game is shown a change goes in one step with the game's own picture: a
//! commit of its own would be in the way of the next one. The kernel is reached through `Tables` alone, for tests to stand in for it.

use std::io;
use std::time::Duration;

use super::atomic::{Pipe, Request};
use super::card::Card;
use super::uapi;
use crate::night::colour::{self, Mired};

/// The time between two steps of a glide: all the way takes some 3 s.
const STEP: Duration = Duration::from_millis(100);

/// How long a game that draws nothing is waited for, before its display is
/// told by a commit of its own after all.
const PATIENCE: Duration = Duration::from_millis(500);

/// How long after each refusal the display is told again; after the last it
/// is left as it is, until something else is wanted or the display is ours
/// anew.
const WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(10),
    Duration::from_secs(60),
];

/// What a card does for a table.
pub(super) trait Tables {
    fn make(&self, table: &[u8]) -> io::Result<u32>;
    fn free(&self, blob: u32);
    /// Whether the kernel would take `request`; nothing is changed.
    fn takes(&self, request: &Request, flags: u32) -> bool;
}

impl Tables for Card {
    fn make(&self, table: &[u8]) -> io::Result<u32> {
        self.create_blob(table)
    }

    fn free(&self, blob: u32) {
        // Nothing to do about a failure: closing the card frees it.
        let _ = self.destroy_blob(blob);
    }

    fn takes(&self, request: &Request, flags: u32) -> bool {
        self.commit(request, uapi::ATOMIC_TEST_ONLY | flags, 0)
            .is_ok()
    }
}

#[derive(Debug)]
pub struct Tint {
    /// The entries of the CRTC's table; none, where it has no table.
    size: usize,
    goal: Mired,
    /// What the display was last told, and whether it still has that: not
    /// before the first time, nor after others had it.
    told: Mired,
    sure: bool,
    /// What the request being made tells it, and the blob made for that; 0
    /// is no table, which is neutral.
    telling: Option<(Mired, u32)>,
    /// Nothing is told before this.
    next: Duration,
    refusals: usize,
    /// A game is shown, and when the display was last given a picture.
    game: bool,
    drawn: Duration,
    /// Reused.
    table: Vec<u8>,
}

impl Tint {
    /// Of a CRTC with a table of `size` entries, if it has one.
    pub fn of(size: Option<usize>) -> Self {
        Tint {
            size: size.unwrap_or(0),
            goal: Mired::NEUTRAL,
            told: Mired::NEUTRAL,
            sure: false,
            telling: None,
            next: Duration::ZERO,
            refusals: 0,
            game: false,
            drawn: Duration::ZERO,
            table: Vec::new(),
        }
    }

    /// White is to be that of `kelvin` from now on. True if it is to turn warm
    /// and the CRTC has no table for it.
    pub fn want(&mut self, kelvin: u32) -> bool {
        let goal = Mired::of(kelvin);
        let vain = self.size == 0 && self.goal == Mired::NEUTRAL && goal != self.goal;
        if goal != self.goal {
            (self.goal, self.refusals) = (goal, 0);
        }
        vain
    }

    fn tells(&self) -> bool {
        self.size > 0 && self.refusals < WAITS.len()
    }

    /// Whether a game is shown on the display.
    pub fn rides(&mut self, game: bool) {
        self.game = game;
    }

    /// The display is given a picture at `now`.
    pub(super) fn pictured(&mut self, now: Duration) {
        self.drawn = now;
    }

    /// When a picture is to take the colours along, if one is.
    fn behind(&self) -> Option<Duration> {
        let behind = !self.sure || self.told != self.goal;
        (self.tells() && behind).then_some(self.next)
    }

    /// When the display is to be told by a commit of its own, if it is.
    pub fn due(&self) -> Option<Duration> {
        let patient = |next: Duration| match self.game {
            true => next.max(self.drawn.saturating_add(PATIENCE)),
            false => next,
        };
        self.behind().map(patient)
    }

    /// Whether the display may show anything but its own white.
    pub fn warm(&self) -> bool {
        self.size > 0 && self.told != Mired::NEUTRAL
    }

    /// Adds to `request` what is due by `now`; true if there was anything. A
    /// mode set (`setting`) says all of it, and goes straight to the end of a
    /// glide: the display is dark meanwhile. `picture` says the request shows
    /// one.
    pub(super) fn tell(
        &mut self,
        card: &impl Tables,
        pipe: &Pipe,
        request: &mut Request,
        now: Duration,
        (setting, picture): (bool, bool),
    ) -> bool {
        let due = match (setting, picture) {
            (true, _) => self.tells().then_some(self.next),
            (false, true) => self.behind(),
            (false, false) => self.due(),
        };
        if due.is_none_or(|due| due > now) {
            return false;
        }
        let level = match setting || self.game {
            true => self.goal,
            false => self.told.toward(self.goal),
        };
        let blob = match level {
            Mired::NEUTRAL => Ok(0),
            _ => {
                colour::table(level, self.size, &mut self.table);
                card.make(&self.table)
            }
        };
        let Ok(blob) = blob else {
            self.refused(now);
            return false;
        };
        pipe.tint(request, blob);
        self.telling = Some((level, blob));
        true
    }

    /// The kernel answered the request `tell` added to. What it took it keeps
    /// by itself.
    pub(super) fn answered(&mut self, card: &impl Tables, taken: bool, now: Duration) {
        let Some((level, blob)) = self.telling.take() else {
            return;
        };
        if blob != 0 {
            card.free(blob);
        }
        if taken {
            (self.told, self.sure) = (level, true);
            (self.next, self.refusals) = (now.saturating_add(STEP), 0);
        }
    }

    /// Whether what `request` tells of colours is why the kernel refused it
    /// with `flags`: then they are left out of what is committed for a while.
    /// The kernel is asked whether it would take the rest.
    pub(super) fn at_fault(
        &mut self,
        card: &impl Tables,
        pipe: &Pipe,
        request: &Request,
        flags: u32,
        now: Duration,
    ) -> bool {
        let mut rest = request.clone();
        pipe.untinted(&mut rest);
        // Even if not, what comes next goes without them.
        self.refused(now);
        rest.is_empty() || card.takes(&rest, flags)
    }

    /// The display would not be told.
    pub fn refused(&mut self, now: Duration) {
        let wait = WAITS[self.refusals.min(WAITS.len() - 1)];
        self.next = now.saturating_add(wait);
        self.refusals = self.refusals.saturating_add(1);
    }

    /// Nothing is told before `at`.
    pub fn postpone(&mut self, at: Duration) {
        self.next = self.next.max(at);
    }

    /// The display was given back its own white, outside of a picture.
    pub fn neutral(&mut self) {
        (self.told, self.sure) = (Mired::NEUTRAL, false);
    }

    /// Others may have had the display, or it lost what it was told: it is
    /// told anew, at once.
    pub fn doubt(&mut self) {
        (self.sure, self.refusals, self.next) = (false, 0, Duration::ZERO);
    }
}

#[cfg(test)]
mod tests;
