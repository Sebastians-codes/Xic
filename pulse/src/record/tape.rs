//! A piece of the record laid out to be seen: what was at any moment of it, also between two
//! frames.

use std::collections::{HashMap, VecDeque};

use super::{Frame, GAP, Kept, Record};
use crate::body::{Did, LOOK, Pace, TREND, Trace, Waiting, beats};
use crate::game::{self, Play, Spell};
use crate::heart::{Beat, Drive};

/// Seconds from one beat to the next at most: at rest, and as late as one can be.
const LONGEST: f64 = 3.0;

/// Frames that follow one another.
#[derive(Debug, Default)]
pub struct Tape(Vec<Frame>);

fn mix(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

impl Tape {
    /// The frame at that moment or the one before it, and how far it is to the next. Nothing
    /// where nobody recorded.
    fn place(&self, at: f64) -> Option<(usize, f32)> {
        let next = self.0.partition_point(|frame| frame.at < at);
        let to = self.0.get(next)?;
        if to.at == at {
            return Some((next, 0.0));
        }
        let from = self.0.get(next.checked_sub(1)?)?;
        let long = to.at - from.at;
        (long <= GAP).then(|| (next - 1, ((at - from.at) / long) as f32))
    }

    /// All of it at a moment, or at the nearest that was recorded.
    pub fn frame(&self, at: f64) -> Option<Frame> {
        let Some((index, part)) = self.place(at) else {
            let off = |frame: &&Frame| (frame.at - at).abs();
            return self.0.iter().min_by(|a, b| off(a).total_cmp(&off(b))).cloned();
        };
        let from = &self.0[index];
        let to = self.0.get(index + 1).filter(|_| part > 0.0).unwrap_or(from);
        let of = |of: fn(&Frame) -> f32| mix(of(from), of(to), part);
        let threads = to.threads.iter().enumerate();
        // what stands still between two frames is that of the nearer one
        let near = if part < 0.5 { from } else { to };
        Some(Frame {
            at,
            share: of(|frame| frame.share),
            threads: threads
                .map(|(thread, to)| {
                    mix(from.threads.get(thread).copied().unwrap_or(*to), *to, part)
                })
                .collect(),
            waiting: Waiting {
                cpu: of(|frame| frame.waiting.cpu),
                memory: of(|frame| frame.waiting.memory),
                disk: of(|frame| frame.waiting.disk),
            },
            memory: near.memory,
            network: Pace { into: of(|f| f.network.into), out: of(|f| f.network.out) },
            disk: Pace { into: of(|f| f.disk.into), out: of(|f| f.disk.out) },
            heat: near.heat,
            cards: near.cards.clone(),
            battery: near.battery,
            loads: Self::loads(from, to, part),
            games: near.games.clone(),
        })
    }

    /// Goes on to a frame that comes after it.
    pub fn end_with(&mut self, frame: Frame) {
        if self.0.last().is_none_or(|last| last.at < frame.at) {
            self.0.push(frame);
        }
    }

    /// The games as they ran in the seconds before a moment, as far as they were played then.
    pub fn games(&self, at: f64) -> Vec<Play> {
        let Some(end) = self.0.len().checked_sub(1) else { return Vec::new() };
        let next = self.0.partition_point(|frame| frame.at < at).min(end);
        let first = self.0.partition_point(|frame| frame.at < at - game::KEPT).min(next);
        let play = |name: &str| {
            let of = |frame: &'_ Frame| frame.games.iter().position(|spell| *spell.name == *name);
            let spells = self.0[first..=next].iter();
            let spells = spells.filter_map(|frame| Some((frame.at, &frame.games[of(frame)?])));
            Spell::play(spells, at)
        };
        self.0[next].games.iter().filter_map(|spell| play(&spell.name)).collect()
    }

    /// The programs of either of two frames.
    fn loads(from: &Frame, to: &Frame, part: f32) -> Vec<Kept> {
        let mut before: HashMap<&str, &Kept> =
            from.loads.iter().map(|load| (&*load.name, load)).collect();
        let faded = |load: &Kept, by: f32| Kept {
            share: load.share * by,
            parts: load.parts.iter().map(|share| share * by).collect(),
            ..load.clone()
        };
        let mut loads: Vec<Kept> = to
            .loads
            .iter()
            .map(|to| {
                let Some(from) = before.remove(&*to.name) else { return faded(to, part) };
                let near = if part < 0.5 { from } else { to };
                let share = |of: &Kept, index| of.parts.get(index).copied().unwrap_or(0.0);
                let parts = 0..from.parts.len().max(to.parts.len());
                Kept {
                    share: mix(from.share, to.share, part),
                    parts: parts.map(|i| mix(share(from, i), share(to, i), part)).collect(),
                    ..near.clone()
                }
            })
            .collect();
        loads.extend(before.into_values().map(|load| faded(load, 1.0 - part)));
        loads
    }

    /// What a program did at each frame. Where nobody recorded there is a moment without anything.
    pub fn trace(&self, name: &str) -> Trace {
        let mut trace = Vec::with_capacity(self.0.len());
        for (nth, frame) in self.0.iter().enumerate() {
            let before = nth.checked_sub(1).map(|before| self.0[before].at);
            if before.is_some_and(|before| frame.at - before > GAP) {
                trace.push((frame.at - LOOK, None));
            }
            // one that is not in it did nothing, or was not there
            let kept = frame.loads.iter().find(|kept| &*kept.name == name);
            let did = kept.map_or_else(Did::default, |kept| Did {
                beats: beats(kept.share),
                held: kept.held.all() as f32,
                traffic: kept.traffic,
            });
            trace.push((frame.at, Some(did)));
        }
        trace
    }

    /// A value for each look up to a moment, the newest last, as far back as it was recorded.
    pub fn trend(&self, at: f64, of: impl Fn(&Frame) -> f32) -> VecDeque<f32> {
        let values: Vec<f32> = self.0.iter().map(of).collect();
        let looks = (0..TREND).map_while(|back| {
            let (index, part) = self.place(at - back as f64 * LOOK)?;
            Some(mix(values[index], values.get(index + 1).copied().unwrap_or(values[index]), part))
        });
        let mut trend: VecDeque<f32> = looks.collect();
        trend.make_contiguous().reverse();
        trend
    }
}

impl Record {
    /// The frames from the one before a moment to the one after another.
    pub fn tape(&self, from: f64, to: f64) -> Tape {
        let end = (self.index(to) + 1).min(self.moments.len());
        let from = self.index(from).saturating_sub(1).min(end);
        Tape((from..end).filter_map(|index| self.frame(index)).collect())
    }

    /// The first moment it knows and the last.
    pub fn ends(&self) -> Option<[f64; 2]> {
        Some([self.moments.first()?.at, self.moments.last()?.at])
    }

    /// The moments before and after a time in which nobody recorded.
    pub fn hole(&self, at: f64) -> Option<[f64; 2]> {
        let next = self.index(at);
        let (from, to) = (self.moments.get(next.checked_sub(1)?)?.at, self.moments.get(next)?.at);
        (to - from > GAP && at < to).then_some([from, to])
    }

    /// How many beats there had been by then.
    fn count(&self, at: f64) -> f64 {
        let next = self.index(at);
        let Some(to) = self.moments.get(next) else {
            return self.beats.last().copied().unwrap_or(0.0);
        };
        let left = (to.at - at) * f64::from(to.rate) / 60.0;
        let before = next.checked_sub(1).map_or(self.beats[next], |before| self.beats[before]);
        (self.beats[next] - left).max(before)
    }

    /// When there had been so many.
    fn when(&self, count: f64) -> Option<(usize, f64)> {
        let next = self.beats.partition_point(|beats| *beats < count);
        let to = self.moments.get(next)?;
        Some((next, to.at - (self.beats[next] - count) * 60.0 / f64::from(to.rate.max(1.0))))
    }

    /// The beats from one moment to another. They follow from the rate alone, so whoever goes
    /// back to a moment finds the same ones there.
    pub fn beats(&self, from: f64, to: f64) -> Vec<Beat> {
        let begin = |number: i64| {
            let (moment, _) = self.when(number as f64)?;
            let uneven = self.moments[moment].uneven.sqrt();
            let late = f64::from(uneven * crate::heart::stagger(number as u32).min(0.5));
            self.when(number as f64 + late)
        };
        let (first, last) = (self.count(from).floor() as i64, self.count(to).ceil() as i64);
        (first..=last)
            .filter_map(|number| {
                let (moment, at) = begin(number)?;
                let moment = &self.moments[moment];
                let whole = 60.0 / f64::from(moment.rate.max(1.0));
                // the next one may be after a time in which nobody recorded
                let gap = begin(number + 1).map_or(whole, |(_, next)| next - at).min(LONGEST);
                let uneven = moment.uneven.sqrt();
                let drive = Drive { rate: moment.rate, tall: moment.tall, uneven };
                Some(Beat { at, gap: gap as f32, drive })
            })
            .collect()
    }
}
