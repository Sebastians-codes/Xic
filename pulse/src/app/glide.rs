//! Nothing jumps. What is seen of a figure is on its way to what it is, and a light goes from row
//! to row. All figures go the same part of the way in the same time: so a sum stays one.

use std::collections::HashMap;
use std::sync::Arc;

use crate::body::{Body, Cause, Pace, UNKNOWN};

/// How much of the way a figure goes in so many seconds.
pub fn part(seconds: f32) -> f32 {
    1.0 - (-seconds.max(0.0) * 7.0).exp()
}

/// The same for what is under somebody's hand.
pub fn quick(seconds: f32) -> f32 {
    1.0 - (-seconds.max(0.0) * 20.0).exp()
}

/// Goes that part of the way, and the last `near` of it at once. Answers whether it still goes.
pub fn go(seen: &mut f32, to: f32, part: f32, near: f32) -> bool {
    let left = to - *seen;
    *seen = if left.abs() <= near { to } else { *seen + left * part };
    *seen != to
}

/// 0 below `from`, 1 above `to`, and a soft way between them.
pub fn between(at: f32, from: f32, to: f32) -> f32 {
    let part = ((at - from) / (to - from)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// The light on a row of a list.
#[derive(Clone, Copy, Debug, Default)]
pub struct Light {
    /// In rows from the first.
    pub at: f32,
    /// How much of it there is, 0 to 1.
    pub bright: f32,
}

impl Light {
    /// Goes to a row, or out where there is none. Answers whether it still goes.
    pub fn follow(&mut self, to: Option<f32>, seconds: f32) -> bool {
        if let Some(to) = to {
            // one that is lit anew comes up where it is wanted, and not from far away
            let moved = if self.bright < 0.02 { 1.0 } else { quick(seconds) };
            go(&mut self.at, to, moved, 0.01);
        }
        let bright = if to.is_some() { 1.0 } else { 0.0 };
        let fades = go(&mut self.bright, bright, 1.0 - (-seconds.max(0.0) * 13.0).exp(), 0.01);
        fades || to.is_some_and(|to| to != self.at)
    }

    /// How much of it falls on the row at `place`.
    pub fn on(&self, place: f32) -> f32 {
        self.bright * (1.0 - (self.at - place).abs()).max(0.0)
    }
}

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
    fn a_figure_gets_there_and_a_sum_stays_one_on_the_way() {
        let (mut all, mut one, mut other) = (50.0, 0.0, 0.0);
        for _ in 0..30 {
            let part = part(1.0 / 60.0);
            go(&mut all, 90.0, part, 1e-3);
            go(&mut one, 30.0, part, 1e-3);
            go(&mut other, 10.0, part, 1e-3);
            assert!((50.0 + one + other - all).abs() < 0.01);
        }
        assert!((88.0..90.0).contains(&all), "{all}");
        assert!(go(&mut all, 90.0, 0.5, 1e-3) && !go(&mut all, 90.0, 0.5, 1.0));
    }

    #[test]
    fn a_light_glides_from_row_to_row_and_comes_up_where_it_is_wanted() {
        let mut light = Light::default();
        light.follow(Some(7.0), 0.02);
        assert!(light.at == 7.0 && light.bright < 0.5);
        while light.follow(Some(7.0), 0.02) {}
        assert_eq!((light.on(7.0), light.on(8.0), light.on(7.25)), (1.0, 0.0, 0.75));
        assert!(light.follow(Some(8.0), 0.02) && (7.1..7.9).contains(&light.at));
        while light.follow(None, 0.02) {}
        assert_eq!(light.bright, 0.0);
    }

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
