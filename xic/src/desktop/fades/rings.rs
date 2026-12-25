//! The ring's colours on the monitors that have their own, each turning to
//! new ones by itself. Pure.

use std::time::Duration;

use super::tint::{along, mixed};
use crate::render::scene::Look;

/// The two ends of a ring's gradient, `0xRRGGBB`.
type Ends = [u32; 2];

/// The ring's colours on the monitor of a connector.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub connector: String,
    pub colours: Ends,
}

/// Colours on their way to a ring's.
#[derive(Clone, Copy, Debug)]
struct Turn {
    from: Ends,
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
        shown: impl Fn(&Rings, &str) -> Ends,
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
            [look.focus_ring, look.focus_ring_end] = turn.map_or(ring.colours, |turn| {
                let along = along(turn.started, turn.over, now);
                std::array::from_fn(|i| mixed(turn.from[i], ring.colours[i], along))
            });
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
