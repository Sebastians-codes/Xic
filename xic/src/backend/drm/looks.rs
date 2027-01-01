//! What a look at the card's connectors is to do, and what becomes of the
//! displays given up. Pure.

use std::time::Duration;

use super::choose::Connector;

/// What a look at the connectors is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// A probe that a device message asked for is done.
    Message,
    /// The display is ours again.
    Back,
    /// What is wanted of them changed: a mode chosen, a display given up.
    Wanted,
    /// A display refused is to be tested once more.
    Later,
}

/// When after a look a display still refused is tested again: one just
/// switched on may send its only message before the kernel takes its mode.
pub const RETESTS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
];

/// How long after one series of tests began no other does.
pub const SERIES: Duration = Duration::from_secs(30);

/// A display gone and set anew so often since its messages began is not
/// helped by it, and each time may black the others out: from then on its
/// screen is held, and its probes are made [`APART`].
pub const SETS: u8 = 3;
pub const APART: Duration = Duration::from_secs(60);

/// Messages this far apart are no longer the same run of them.
pub const QUIET: Duration = Duration::from_secs(30);

/// How long after a display is lit again it is probed: one that dropped its
/// connection while dark takes a moment to be back.
pub const WAKING: Duration = Duration::from_secs(5);

/// Messages closer than this are one burst.
const BURST: Duration = Duration::from_secs(2);

/// A display seen gone from its screen: how often, and whether it still is.
#[derive(Debug)]
struct Left {
    connector: u32,
    times: u8,
    away: bool,
}

/// What is to be done next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// The connectors are to be probed, and then looked at.
    Probe,
    /// A look, to test a display refused once more.
    Test,
}

/// The probes and looks still to be made, at times of the clock given.
///
/// A monitor with no input may drop its connection for a moment and send
/// messages over it every few seconds, and only a probe made in that moment
/// sees it: then it is let go, found again and set anew, which ends it. So a
/// probe follows the first message at once and another the last.
#[derive(Debug, Default)]
pub struct Owed {
    /// When the next probe is to be made.
    probe: Option<Duration>,
    /// When the last one was, and how long after it the next may be.
    probed: Option<Duration>,
    apart: Duration,
    /// When the last message came.
    heard: Option<Duration>,
    left: Vec<Left>,
    round: usize,
    /// When the series of tests began, and how many of them were made.
    tests: Option<(Duration, usize)>,
}

impl Owed {
    /// A device message came at `now`, or one may have been missed.
    pub fn message(&mut self, now: Duration) {
        self.forget(now);
        if self.heard.is_some_and(|at| now.saturating_sub(at) >= BURST) {
            self.round = self.round.wrapping_add(1);
        }
        self.heard = Some(now);
        self.ask(now);
    }

    /// A probe from `from` on, as far from the last as probes are to be.
    fn ask(&mut self, from: Duration) {
        let at = self.probed.map_or(from, |at| (at + self.apart).max(from));
        self.probe = Some(self.probe.map_or(at, |due| due.min(at)));
    }

    /// A display we had dark is lit again.
    pub fn lit(&mut self, now: Duration) {
        self.ask(now + WAKING);
    }

    /// Which burst of messages this is.
    pub fn round(&self) -> usize {
        self.round
    }

    /// Once the messages have stopped, nothing is held against any display.
    fn forget(&mut self, now: Duration) {
        if self.heard.is_some_and(|at| now.saturating_sub(at) >= QUIET) {
            self.left.clear();
            self.apart = Duration::ZERO;
        }
    }

    /// The connectors whose screens stay, whatever is found on them.
    pub fn held(&self) -> impl Iterator<Item = u32> {
        let held = self.left.iter().filter(|l| l.away && l.times > SETS);
        held.map(|l| l.connector)
    }

    /// A look for `why` was made at `now`, with screens on the connectors
    /// `shown` before it and displays found on those `there`; whether one of
    /// them is still `refused` and may be tried.
    pub fn looked(&mut self, why: Why, now: Duration, shown: &[u32], there: &[u32], refused: bool) {
        match why {
            Why::Message => {
                self.gone_from(now, shown, there);
                self.series(now, refused);
            }
            // A display given up may have no message to come, as at startup.
            Why::Wanted => self.series(now, refused),
            // What was away is probed anew, and nothing is held from before.
            Why::Back => {
                *self = Owed::default();
                self.message(now);
            }
            Why::Later => {}
        }
    }

    /// Starts the tests of a display refused, unless some were just made.
    fn series(&mut self, now: Duration, refused: bool) {
        let spent = |(at, _): (Duration, usize)| now.saturating_sub(at) >= SERIES;
        if refused && self.tests.is_none_or(spent) {
            self.tests = Some((now, 0));
        }
    }

    fn gone_from(&mut self, now: Duration, shown: &[u32], there: &[u32]) {
        self.forget(now);
        for one in &mut self.left {
            one.away &= !there.contains(&one.connector);
        }
        for &connector in shown.iter().filter(|c| !there.contains(c)) {
            let at = self.left.iter().position(|l| l.connector == connector);
            let at = at.unwrap_or_else(|| {
                self.left.push(Left {
                    connector,
                    times: 0,
                    away: false,
                });
                self.left.len() - 1
            });
            let one = &mut self.left[at];
            // One held is still the one gone before.
            if !(one.away && one.times > SETS) {
                (one.times, one.away) = (one.times.saturating_add(1), true);
            }
        }
        // Gone for good, it is let go once the messages have stopped.
        if self.held().next().is_some() {
            let then = now + QUIET;
            self.probe = Some(self.probe.map_or(then, |at| at.min(then)));
        }
        // One gone and not held is looked for without waiting.
        let spent = self.left.iter().any(|l| l.times >= SETS);
        let waited = self.left.iter().all(|l| !l.away || l.times > SETS);
        self.apart = match spent && waited {
            true => APART,
            false => Duration::ZERO,
        };
    }

    fn test_due(&self) -> Option<Duration> {
        let (began, made) = self.tests?;
        Some(began + *RETESTS.get(made)?)
    }

    /// When the next is due; no probe while one is `probing`.
    pub fn due(&self, probing: bool) -> Option<Duration> {
        let probe = self.probe.filter(|_| !probing);
        probe.into_iter().chain(self.test_due()).min()
    }

    /// What is due at `now`, if anything is.
    pub fn take(&mut self, now: Duration, probing: bool) -> Option<Due> {
        let past = |at: Option<Duration>| at.is_some_and(|at| at <= now);
        if !probing && past(self.probe) {
            (self.probe, self.probed) = (None, Some(now));
            return Some(Due::Probe);
        }
        if past(self.test_due())
            && let Some((_, made)) = &mut self.tests
        {
            *made += 1;
            return Some(Due::Test);
        }
        None
    }
}

/// How often a display given up is let back for a mode set, until it is seen
/// unplugged: each try may blink, and its commits send messages of their own.
pub const AGAIN: u8 = 3;

#[derive(Debug, Clone, Copy)]
struct One {
    connector: u32,
    /// Left alone for now.
    out: bool,
    tries: u8,
}

/// The connectors whose displays took no commit.
#[derive(Debug, Default)]
pub struct GivenUp(Vec<One>);

impl GivenUp {
    fn of(&mut self, connector: u32) -> Option<&mut One> {
        self.0.iter_mut().find(|o| o.connector == connector)
    }

    pub fn give_up(&mut self, connector: u32) {
        match self.of(connector) {
            Some(one) => one.out = true,
            None => self.0.push(One {
                connector,
                out: true,
                tries: 0,
            }),
        }
    }

    /// Whether the display there is to be left alone.
    pub fn holds(&self, connector: u32) -> bool {
        self.0.iter().any(|o| o.connector == connector && o.out)
    }

    /// `connected` have a display: the others are forgotten, to be tried anew
    /// when one comes back.
    pub fn looked(&mut self, connected: &[u32]) {
        self.0.retain(|o| connected.contains(&o.connector));
    }

    /// Whether the display there, left alone, may be tried once more.
    pub fn may_try(&self, connector: u32) -> bool {
        let left = |o: &One| o.out && o.tries < AGAIN;
        self.0.iter().any(|o| o.connector == connector && left(o))
    }

    /// The display there took a picture: nothing is held against it. One
    /// left alone shows none.
    pub fn shows(&mut self, connector: u32) {
        self.0.retain(|o| o.connector != connector || o.out);
    }

    /// It is tried once more.
    pub fn let_back(&mut self, connector: u32) {
        if let Some(one) = self.of(connector) {
            one.out = false;
            one.tries = one.tries.saturating_add(1);
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Puts first the connector of `shown` whose turn it is in `round`: a probe
/// asks one after another, and one dropped for a moment is seen only by a
/// detect begun in that moment.
pub fn order(ids: &mut [u32], shown: &[u32], round: usize) {
    let turn = round.checked_rem(shown.len()).map(|at| shown[at]);
    if let Some(at) = ids.iter().position(|&id| Some(id) == turn) {
        ids.rotate_left(at);
    }
}

/// Keeps each screen of `stay` among what is planned, in place of what was
/// found on its connector, unless another needs its CRTC. `way` says the
/// connector and CRTC of one.
pub fn hold<T>(plans: &mut Vec<T>, stay: impl Iterator<Item = T>, way: impl Fn(&T) -> (u32, u32)) {
    for screen in stay {
        let (connector, crtc) = way(&screen);
        let free = |p: &T| way(p).0 == connector || way(p).1 != crtc;
        if plans.iter().all(free) {
            plans.retain(|p| way(p).0 != connector);
            plans.push(screen);
        }
    }
}

/// What a look found, for the log: each connector, and what of it.
pub fn said(all: &[Connector], given_up: &GivenUp) -> String {
    let one = |c: &Connector| {
        let what = match (c.connected, c.modes.is_empty()) {
            (false, _) => "not connected",
            (true, true) => "connected with no modes",
            (true, false) if given_up.holds(c.id) => "connected, given up",
            (true, false) => "connected",
        };
        format!("{} {what}", c.name())
    };
    all.iter().map(one).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests;
