//! The body as it was at a moment of the record.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Body, Card, LOOK, Load, Sign, Signs};
use crate::record::{Frame, Kept, Tape};

impl Load {
    /// What is kept of it says nothing of its processes but how busy they were.
    pub fn kept(of: Kept) -> Self {
        let Kept { name, share, held, count, parts } = of;
        Self { share, held, count: count as usize, busy: parts, ..Self::new(name) }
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
                let busy = |frame: &Frame| {
                    let doing = frame.cards.get(card).and_then(|(_, doing)| *doing);
                    f32::from(doing.and_then(|doing| doing.busy).unwrap_or(0)) / 100.0
                };
                let (maker, now) = frame.cards[card];
                Card { maker, sign: Sign { now, trend: trend(&busy) } }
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
}
