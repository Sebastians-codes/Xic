//! A game that draws faster than its display refreshes. Its picture made
//! right after a refresh is a refresh old by the next one, and what it drew
//! meanwhile waits for the one after. So the picture is made late instead,
//! just in time for the same refresh, of the newest frame there is then.
//! Only for a game whose frames are seen to go to waste, scanned out as they
//! are: any other's go out as ever, and so does one that tears.

use std::time::Duration;

use wire::proto::wp_presentation_feedback::kind;

use crate::config;
use crate::event_loop::{Backend, EventLoop};
use crate::log::Level;
use crate::render::scene::SurfaceKey;
use crate::server::Shown;

/// What of a refresh is kept for the kernel to flip in, at first.
const RESERVE: Duration = Duration::from_millis(2);

/// How many more frames than refreshes a game has to draw. One hardly faster
/// than the display has none to spare: with its newest shown, a refresh would
/// now and then find no new one.
const SPARE: f32 = 0.2;

/// Over about how many pictures that is looked at.
const OVER: f32 = 32.0;

/// The most of them that count for one picture, so that a menu at a thousand
/// a second is soon forgotten.
const MOST: u64 = 2;

/// Refreshes missed no further apart than this say that more has to be kept;
/// one alone may be anything.
const AGAIN: Duration = Duration::from_secs(5);

/// One monitor's.
#[derive(Debug)]
struct Newest {
    number: u32,
    /// What the game draws in, and which of its frames the last picture made
    /// holds.
    holds: Option<(SurfaceKey, u64)>,
    /// How many of its frames were replaced before any picture held them, on
    /// average for each picture.
    spare: f32,
    /// The last refresh that showed a buffer of its, and the time to the next.
    refresh: Option<(Duration, Duration)>,
    /// The next picture is being made late.
    late: bool,
    /// The refresh the last picture was made late for.
    meant: Option<Duration>,
    missed: Option<Duration>,
    reserve: Duration,
}

impl Newest {
    fn of(number: u32) -> Self {
        Newest {
            number,
            holds: None,
            spare: 0.0,
            refresh: None,
            late: false,
            meant: None,
            missed: None,
            reserve: RESERVE,
        }
    }

    /// A picture was made holding a frame of `game`, by its number.
    fn made(&mut self, game: Option<(SurfaceKey, u64)>) {
        if self.holds.map(|h| h.0) != game.map(|g| g.0) {
            *self = Newest::of(self.number);
        }
        if let (Some((_, before)), Some((_, version))) = (self.holds, game) {
            let wasted = version.saturating_sub(before).saturating_sub(1).min(MOST);
            self.spare += (wasted as f32 - self.spare) / OVER;
        }
        self.holds = game;
        let late = std::mem::take(&mut self.late);
        let next = self.refresh.map(|(last, period)| last + period);
        self.meant = next.filter(|_| late);
    }

    /// The display showed it.
    fn shown(&mut self, shown: Shown) {
        let meant = self.meant.take();
        // Torn or composed, there is nothing to be late for.
        let straight = kind::VSYNC | kind::ZERO_COPY;
        if shown.flags & straight != straight || shown.refresh == 0 {
            (self.refresh, self.spare) = (None, 0.0);
            return;
        }
        let period = Duration::from_nanos(shown.refresh.into());
        self.refresh = Some((shown.at, period));
        if meant.is_some_and(|at| shown.at > at + period / 8) {
            let before = self.missed.replace(shown.at);
            if before.is_some_and(|at| shown.at.saturating_sub(at) <= AGAIN) {
                self.reserve += period / 12;
            }
        }
    }

    /// Until when the next picture waits for newer frames, if it is to.
    fn until(&self, now: Duration) -> Option<Duration> {
        let (last, period) = self.refresh.filter(|_| self.spare >= SPARE)?;
        // With more than half a refresh to be kept there is little to gain,
        // and refreshes to lose.
        let kept = self.reserve <= period / 2;
        let until = (last + period).saturating_sub(self.reserve);
        (kept && until > now).then_some(until)
    }
}

/// By monitor.
#[derive(Debug, Default)]
pub(super) struct Newests(Vec<Newest>);

impl Newests {
    fn on(&mut self, number: u32) -> &mut Newest {
        let found = self.0.iter().position(|n| n.number == number);
        let at = found.unwrap_or_else(|| {
            self.0.push(Newest::of(number));
            self.0.len() - 1
        });
        &mut self.0[at]
    }
}

impl EventLoop {
    /// What the game on monitor `number` draws in, if a buffer of it may be all
    /// of the picture, and the number of its newest frame.
    fn game_on(&self, number: u32) -> Option<(SurfaceKey, u64)> {
        self.server.topmost(self.desktop.scanned_on(number)?)
    }

    /// A picture of monitor `number` was made.
    pub(in crate::event_loop) fn newest_made(&mut self, number: u32) {
        let game = self.game_on(number);
        self.told.newest.on(number).made(game);
    }

    /// The display showed it.
    pub(in crate::event_loop) fn newest_shown(&mut self, number: u32, shown: Shown) {
        let newest = self.told.newest.on(number);
        let before = newest.reserve;
        newest.shown(shown);
        if newest.reserve != before {
            let kept = newest.reserve;
            crate::log!(
                Level::Debug,
                "monitor {number} missed refreshes: {kept:?} of each kept to flip in"
            );
        }
    }

    /// Until when a picture of monitor `number` waits for a newer frame of
    /// the game on it. A host's window takes pictures as they come.
    pub(super) fn awaits_newer(&mut self, number: u32) -> Option<Duration> {
        let now = self.server.shared.now;
        if !config::NEWEST || matches!(self.backend, Backend::Nested(_)) {
            return None;
        }
        let until = self.told.newest.on(number).until(now)?;
        let holds = self.told.newest.on(number).holds.map(|h| h.0);
        let game = self.game_on(number).map(|g| g.0);
        if self.desktop.picking() || game != holds {
            return None;
        }
        self.told.newest.on(number).late = true;
        Some(until)
    }
}

#[cfg(test)]
mod tests;
