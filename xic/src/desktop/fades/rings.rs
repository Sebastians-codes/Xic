//! The ring's colours on the monitors that have their own, each turning to
//! new ones by itself. Pure.

use std::time::Duration;

use super::tint::{along, mixed};
use crate::render::scene::Look;

/// A ring's, `0xRRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    pub from: u32,
    /// What it passes half way, where that is not what lies between the two.
    pub middle: Option<u32>,
    pub end: u32,
}

impl Colours {
    pub(super) fn of(look: &Look) -> Self {
        Colours {
            from: look.focus_ring,
            middle: look.focus_ring_middle,
            end: look.focus_ring_end,
        }
    }

    fn wear(self, look: &mut Look) {
        look.focus_ring = self.from;
        look.focus_ring_middle = self.middle;
        look.focus_ring_end = self.end;
    }

    /// What lies half way, given or not.
    fn halfway(self) -> u32 {
        self.middle
            .unwrap_or_else(|| mixed(self.from, self.end, 0.5))
    }

    /// This far (0 to 1) on the way to others.
    fn towards(self, to: Self, along: f32) -> Self {
        let bent = self.middle.is_some() || to.middle.is_some();
        Colours {
            from: mixed(self.from, to.from, along),
            middle: bent.then(|| mixed(self.halfway(), to.halfway(), along)),
            end: mixed(self.end, to.end, along),
        }
    }
}

/// The ring's colours on the monitor of a connector.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub connector: String,
    pub colours: Colours,
}

/// Colours on their way to a ring's.
#[derive(Clone, Copy, Debug)]
struct Turn {
    from: Colours,
    started: Duration,
    /// How long all of it takes, more than nothing.
    over: Duration,
}

#[derive(Debug, Default)]
pub(super) struct Rings(Vec<(Ring, Option<Turn>)>);

impl Rings {
    /// These from now on, instead of what is `shown` on each one's monitor. A
    /// ring that stays the same goes on with what it was doing.
    pub(super) fn set(
        &mut self,
        rings: Vec<Ring>,
        shown: impl Fn(&Rings, &str) -> Colours,
        (started, over): (Duration, Duration),
    ) {
        let next = rings.into_iter().map(|ring| {
            if let Some((_, turn)) = self.0.iter().find(|(old, _)| *old == ring) {
                return (ring, *turn);
            }
            let from = shown(self, &ring.connector);
            let turns = from != ring.colours && !over.is_zero();
            let turn = turns.then_some(Turn {
                from,
                started,
                over,
            });
            (ring, turn)
        });
        self.0 = next.collect();
    }

    /// `look` as it is on the monitor of this connector.
    pub(super) fn on(&self, mut look: Look, connector: &str, now: Duration) -> Look {
        if let Some((ring, turn)) = self.0.iter().find(|(r, _)| r.connector == connector) {
            let colours = turn.map_or(ring.colours, |turn| {
                let along = along(turn.started, turn.over, now);
                turn.from.towards(ring.colours, along)
            });
            colours.wear(&mut look);
        }
        look
    }

    pub(super) fn settle(&mut self, now: Duration) {
        for (_, turn) in &mut self.0 {
            *turn = turn.filter(|t| now.saturating_sub(t.started) < t.over);
        }
    }

    pub(super) fn turning(&self) -> bool {
        self.0.iter().any(|(_, turn)| turn.is_some())
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Ring> {
        self.0.iter().map(|(ring, _)| ring)
    }
}
