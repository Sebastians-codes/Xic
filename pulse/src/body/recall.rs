//! The body as it was at a moment of the record.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::{Body, Card, Did, LOOK, Load, Pace, Sign, Signs, TREND, Trace, Traffic};
use crate::record::{Frame, Kept, Tape};

impl Load {
    /// What is kept of it says nothing of its processes but how busy they were.
    pub fn kept(of: Kept) -> Self {
        let Kept { name, share, held, count, parts, traffic } = of;
        Self { share, held, traffic, count: count as usize, busy: parts, ..Self::new(name) }
    }
}

impl Body {
    /// Becomes what it was then. The programs keep their places in the list as far as they may.
    pub fn recall(&mut self, tape: &Tape, at: f64) {
        let Some(frame) = tape.frame(at) else { return };
        let trend = |of: &dyn Fn(&Frame) -> f32| tape.trend(at, of);
        self.signs = Signs {
            cpu: Sign { now: frame.share, trend: trend(&|frame| frame.share) },
            heat: frame.heat,
            memory: Sign { now: frame.memory.part(), trend: trend(&|frame| frame.memory.part()) },
            network: Sign {
                now: frame.network,
                trend: trend(&|frame| frame.network.into + frame.network.out),
            },
            disk: Sign { now: frame.disk, trend: trend(&|frame| frame.disk.into + frame.disk.out) },
            cards: Vec::new(),
            battery: frame.battery,
        };
        self.signs.cards = (0..frame.cards.len())
            .map(|card| {
                let (maker, now) = frame.cards[card];
                Card { maker, sign: Sign { now, trend: trend(&|frame| busy(frame, card)) } }
            })
            .collect();

        let mut fresh: HashMap<Arc<str>, Kept> =
            frame.loads.into_iter().map(|load| (load.name.clone(), load)).collect();
        let anew = self.loads.is_empty();
        self.loads.retain_mut(|load| {
            let kept = fresh.remove(&load.name);
            kept.map(|kept| *load = Load::kept(kept)).is_some()
        });
        self.loads.extend(fresh.into_values().map(Load::kept));
        for load in &mut self.loads {
            let share = |frame: &Frame| {
                let kept = frame.loads.iter().find(|kept| kept.name == load.name);
                super::beats(kept.map_or(0.0, |kept| kept.share))
            };
            load.trend = tape.trend(at, share);
        }
        if anew {
            self.sort()
        } else {
            self.settle()
        }
        // of a game the look after it is known as well: its line goes on to there
        self.games = tape.games(at + LOOK);
        (self.share, self.threads) = (frame.share, frame.threads);
        (self.waiting, self.memory) = (frame.waiting, frame.memory);
    }

    /// Has the last minute of everything begin with what was recorded before the first look, so
    /// that it is whole from the start. The last look was at a time.
    pub fn remember(&mut self, mut tape: Tape, at: f64) {
        let looks = self.signs.cpu.trend.len();
        if looks == 0 || looks >= TREND {
            return;
        }
        let first = at - (looks - 1) as f64 * LOOK;
        // from the last frame on it goes to what is now
        tape.end_with(Frame::of(self, first));
        let trend = |of: &dyn Fn(&Frame) -> f32| tape.trend(first - LOOK, of);
        let before = |trend: &mut VecDeque<f32>, older: VecDeque<f32>| {
            let room = TREND.saturating_sub(trend.len());
            older.into_iter().rev().take(room).for_each(|value| trend.push_front(value));
        };
        let both = |pace: Pace| pace.into + pace.out;
        let signs = &mut self.signs;
        before(&mut signs.cpu.trend, trend(&|frame| frame.share));
        before(&mut signs.memory.trend, trend(&|frame| frame.memory.part()));
        before(&mut signs.network.trend, trend(&|frame| both(frame.network)));
        before(&mut signs.disk.trend, trend(&|frame| both(frame.disk)));
        for (nth, card) in signs.cards.iter_mut().enumerate() {
            before(&mut card.sign.trend, trend(&|frame| busy(frame, nth)));
        }
        // one that began since then was not there before
        for load in self.loads.iter_mut().filter(|load| load.trend.len() == looks) {
            let trace = tape.trace(&load.name);
            let mut past = self.pasts.get_mut(&load.name);
            for back in looks..TREND {
                let at = at - back as f64 * LOOK;
                let Some(did) = Did::at(&trace, at) else { break };
                load.trend.push_front(did.beats);
                past.iter_mut().for_each(|past| past.push_front(did));
            }
        }
    }
}

impl Did {
    /// What one did at a moment, which may lie between two that are known.
    fn at(trace: &Trace, at: f64) -> Option<Self> {
        let next = trace.partition_point(|(moment, _)| *moment < at);
        let (to, after) = *trace.get(next)?;
        if to == at {
            return after;
        }
        let (from, before) = *trace.get(next.checked_sub(1)?)?;
        let (before, after) = (before?, after?);
        let part = ((at - from) / (to - from)) as f32;
        let mix = |a: f32, b: f32| a + (b - a) * part;
        let pace = |a: Pace, b: Pace| Pace { into: mix(a.into, b.into), out: mix(a.out, b.out) };
        Some(Self {
            beats: mix(before.beats, after.beats),
            held: mix(before.held, after.held),
            traffic: before.traffic.zip(after.traffic).map(|(a, b)| Traffic {
                disk: a.disk.zip(b.disk).map(|(a, b)| pace(a, b)),
                links: pace(a.links, b.links),
            }),
        })
    }
}

/// How busy a card was.
fn busy(frame: &Frame, card: usize) -> f32 {
    let doing = frame.cards.get(card).and_then(|(_, doing)| *doing);
    f32::from(doing.and_then(|doing| doing.busy).unwrap_or(0)) / 100.0
}
