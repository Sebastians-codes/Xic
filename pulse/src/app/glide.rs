//! Nothing jumps: what is seen of the machine's figures is on its way to what they are. All go the
//! same part of the way in the same time: so a sum stays one.

use std::collections::HashMap;
use std::sync::Arc;

pub use desk::glide::{Light, between, go, part, quick};

use crate::body::{Body, Cause, Pace, UNKNOWN};

/// The figures of the machine as they are seen.
#[derive(Debug, Default)]
pub struct Seen {
    pub rate: f32,
    pub cpu: f32,
    pub heat: f32,
    /// The part of the memory in use, and its bytes.
    pub memory: f32,
    pub used: f32,
    pub network: Pace,
    pub disk: Pace,
    /// Of each graphics card how busy and how hot it is.
    pub cards: Vec<[f32; 2]>,
    /// The beats each program adds.
    beats: HashMap<Arc<str>, f32>,
}

impl Seen {
    pub fn follow(&mut self, body: &Body, seconds: f32) {
        // there is nothing to come from at first
        let part = if self.rate == 0.0 { 1.0 } else { part(seconds) };
        let signs = &body.signs;
        go(&mut self.rate, body.rate(), part, 0.02);
        go(&mut self.cpu, signs.cpu.now, part, 2e-4);
        go(&mut self.heat, signs.heat.unwrap_or(0.0), part, 0.02);
        go(&mut self.memory, signs.memory.now, part, 2e-4);
        go(&mut self.used, body.memory.used() as f32, part, 1e5);
        for (seen, now) in
            [(&mut self.network, signs.network.now), (&mut self.disk, signs.disk.now)]
        {
            go(&mut seen.into, now.into, part, 50.0);
            go(&mut seen.out, now.out, part, 50.0);
        }
        self.cards.resize(signs.cards.len(), [0.0; 2]);
        for (seen, card) in self.cards.iter_mut().zip(&signs.cards) {
            let doing = card.sign.now;
            let busy = doing.and_then(|doing| doing.busy).map_or(0.0, f32::from) / 100.0;
            let heat = doing.and_then(|doing| doing.heat).map_or(0.0, |heat| heat as f32 / 1000.0);
            go(&mut seen[0], busy, part, 2e-3);
            go(&mut seen[1], heat, part, 0.02);
        }
        let mut before = std::mem::take(&mut self.beats);
        for load in &body.loads {
            let mut beats = before.remove(&load.name).unwrap_or(0.0);
            go(&mut beats, load.beats(), part, 2e-3);
            self.beats.insert(load.name.clone(), beats);
        }
        // one that is gone goes down like any other
        for (name, mut beats) in before {
            if go(&mut beats, 0.0, part, 2e-3) {
                self.beats.insert(name, beats);
            }
        }
    }

    /// The beats a program adds.
    pub fn beats(&self, name: &str) -> f32 {
        self.beats.get(name).copied().unwrap_or(0.0)
    }

    /// What raises the rate most, the most first, down to `least` beats.
    pub fn causes(&self, least: f32) -> Vec<Cause> {
        let all = self.beats.iter().filter(|(name, beats)| **beats >= least && &***name != UNKNOWN);
        let mut all: Vec<_> =
            all.map(|(name, beats)| Cause { name: name.clone(), beats: *beats }).collect();
        all.sort_by(|a, b| b.beats.total_cmp(&a.beats).then(a.name.cmp(&b.name)));
        all
    }
}

/// A time that somebody may take elsewhere, seen on its way there.
#[derive(Default)]
pub struct Slide {
    to: f64,
    behind: f64,
}

impl Slide {
    /// How much of a span it slides over at most, however far it is, and how fast, in parts a
    /// second: as the graph does.
    const FAR: f64 = 1.2;
    const FAST: f64 = 13.0;

    /// Hears where it is to be, and how far it went on by itself since.
    pub fn follow(&mut self, to: f64, on: f64, seconds: f64, span: f64) {
        if self.to > 0.0 {
            let off = self.seen() + on - to;
            self.behind = off.clamp(-span * Self::FAR, span * Self::FAR);
        }
        self.to = to;
        self.behind *= (-seconds * Self::FAST).exp();
        if !self.is_moving() {
            self.behind = 0.0;
        }
    }

    pub fn seen(&self) -> f64 {
        self.to + self.behind
    }

    pub fn is_moving(&self) -> bool {
        self.behind.abs() >= 0.005
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::Load;
    use crate::record::Kept;

    #[test]
    fn a_program_that_is_gone_goes_down_like_any_other() {
        let load = |name: &str, share| {
            let (held, parts) = Default::default();
            Load::kept(Kept { name: name.into(), share, held, count: 1, parts, traffic: None })
        };
        let mut body = Body::default();
        body.loads.extend([load("one", 0.2), load("other", 0.1)]);
        let mut seen = Seen::default();
        seen.follow(&body, 0.016);
        assert!((seen.beats("one") - 26.0).abs() < 0.01, "there is nothing to come from at first");
        assert_eq!(seen.causes(1.0).len(), 2);

        body.loads.truncate(1);
        seen.follow(&body, 0.1);
        assert!((2.0..12.0).contains(&seen.beats("other")), "{}", seen.beats("other"));
        (0..200).for_each(|_| seen.follow(&body, 0.016));
        assert_eq!(seen.beats("other"), 0.0);
        assert_eq!(seen.causes(0.0).len(), 1, "and is forgotten then");
    }

    #[test]
    fn a_time_slides_to_where_one_goes_and_never_far() {
        let mut slide = Slide::default();
        slide.follow(1000.0, 0.0, 0.01, 60.0);
        assert!(slide.seen() == 1000.0 && !slide.is_moving(), "the first one is where it is");
        // as time goes on it goes along
        slide.follow(1000.25, 0.25, 0.25, 60.0);
        assert_eq!(slide.seen(), 1000.25);
        // and where somebody takes it, it is seen on its way
        slide.follow(990.0, 0.0, 0.01, 60.0);
        assert!((998.0..1000.0).contains(&slide.seen()), "{}", slide.seen());
        slide.follow(5.0, 0.0, 0.01, 60.0);
        assert!((60.0..77.0).contains(&slide.seen()), "{}", slide.seen());
        (0..100).for_each(|_| slide.follow(5.0, 0.0, 0.01, 60.0));
        assert_eq!(slide.seen(), 5.0);
    }
}
