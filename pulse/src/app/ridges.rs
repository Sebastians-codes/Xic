//! The field of lines. The one in front lives: along it every program has a place of its own, and
//! rises there as high as the beats it adds. Each beat leaves a copy of it behind. Pure: numbers
//! in, heights out.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::body::{Load, MOST, REST};

/// Lines that are kept.
pub const LINES: usize = 64;
/// Heights along one.
const SAMPLES: usize = 420;
/// Places for programs, and how much of the line they take: its ends stay still.
const PLACES: usize = 17;
const SPREAD: f32 = 0.80;
/// How fast the living line follows, in parts a second.
const FOLLOW: f32 = 2.6;
/// Beats from which a program is loud, and how far along the line it then keeps from others.
const LOUD: f32 = 3.0;
const ROOM: f32 = 0.2;
/// Beats from which a program is given a place.
const LEAST: f32 = 0.12;

/// What a beat left behind.
#[derive(Clone, Debug)]
pub struct Line {
    pub heights: Vec<f32>,
    /// When that was, by the heart's clock.
    pub at: f64,
    /// The beats each program added then, of those that had a place.
    pub adds: Vec<(Arc<str>, f32)>,
}

impl Line {
    pub fn adds(&self, name: &str) -> f32 {
        self.adds.iter().find(|(other, _)| &**other == name).map_or(0.0, |(_, beats)| *beats)
    }
}

#[derive(Debug)]
pub struct Ridges {
    /// The one in front, 0 to 1 high at each sample, gliding to what the programs do now.
    pub live: Vec<f32>,
    /// What it was at each beat, the newest first.
    pub lines: VecDeque<Line>,
    /// Which place a program has, and how many lines ago it last rose there.
    places: HashMap<Arc<str>, (usize, usize)>,
}

impl Default for Ridges {
    /// Still, all the way back.
    fn default() -> Self {
        let still = vec![0.0; SAMPLES];
        let line = Line { heights: still.clone(), at: f64::NEG_INFINITY, adds: Vec::new() };
        let lines = std::iter::repeat_n(line, LINES).collect();
        Self { live: still, lines, places: HashMap::new() }
    }
}

/// Where a place is along the line: the first in the middle, the others by turns beside it.
fn middle_of(place: usize) -> f32 {
    let step = SPREAD / PLACES as f32;
    let side = if place.is_multiple_of(2) { -1.0 } else { 1.0 };
    0.5 + side * place.div_ceil(2) as f32 * step
}

/// How high so many beats rise. The root of them, so that a quiet program is seen as well.
pub fn height(beats: f32) -> f32 {
    (beats.max(0.0) / (MOST - REST)).sqrt().min(1.0)
}

impl Ridges {
    /// Where a program is along the line, 0 to 1.
    pub fn place(&self, name: &str) -> Option<f32> {
        self.places.get(name).map(|&(place, _)| middle_of(place))
    }

    /// The program whose place is nearest to `at`.
    pub fn at(&self, at: f32) -> Option<&Arc<str>> {
        let off = |place: usize| (middle_of(place) - at).abs();
        let near = self.places.iter().min_by(|a, b| off(a.1.0).total_cmp(&off(b.1.0)));
        near.filter(|(_, (place, _))| off(*place) < SPREAD / PLACES as f32).map(|(name, _)| name)
    }

    /// Goes on by `seconds`: the living line follows what the programs add now.
    pub fn step(&mut self, loads: &[Load], seconds: f32) {
        let heights = self.heights(loads);
        let part = 1.0 - (-seconds.max(0.0) * FOLLOW).exp();
        for (live, to) in self.live.iter_mut().zip(heights) {
            *live += (to - *live) * part;
        }
    }

    /// One more beat: the line stays behind as it is now.
    pub fn beat(&mut self, loads: &[Load], at: f64) {
        self.give_places(loads);
        let adds = self.adds(loads);
        self.lines.push_front(Line { heights: self.live.clone(), at, adds });
        self.lines.truncate(LINES);
    }

    /// The line as these programs make it, each at its place.
    fn heights(&self, loads: &[Load]) -> Vec<f32> {
        let mut heights = vec![0.0f32; SAMPLES];
        for load in loads {
            if let Some(&(place, _)) = self.places.get(&load.name) {
                raise(&mut heights, load, middle_of(place));
            }
        }
        heights
    }

    fn adds(&self, loads: &[Load]) -> Vec<(Arc<str>, f32)> {
        let placed = loads.iter().filter(|load| self.places.contains_key(&load.name));
        placed.map(|load| (load.name.clone(), load.beats())).collect()
    }

    /// Shows the beats of another time, the newest first. What is on the field already stays, so
    /// that it moves under one's hand and does not come anew.
    pub fn recall(&mut self, beats: impl Iterator<Item = f64>, loads: impl Fn(f64) -> Vec<Load>) {
        let known = self.lines.drain(..).map(|line| (line.at.to_bits(), line));
        let mut known: HashMap<u64, Line> = known.collect();
        let beats: Vec<_> = beats
            .take(LINES)
            .map(|at| match known.remove(&at.to_bits()) {
                Some(line) => (at, Ok(line)),
                None => (at, Err(loads(at))),
            })
            .collect();
        // a place stays a program's as long as one of its hills is to be seen
        self.places.retain(|name, _| {
            beats.iter().any(|(_, line)| match line {
                Ok(line) => line.adds(name) >= LEAST,
                Err(loads) => loads.iter().any(|l| l.name == *name && l.beats() >= LEAST),
            })
        });
        // the oldest first, as they came
        for (at, line) in beats.into_iter().rev() {
            let line = line.unwrap_or_else(|loads| {
                self.settle(&loads);
                Line { heights: self.heights(&loads), at, adds: self.adds(&loads) }
            });
            self.lines.push_front(line);
        }
    }

    /// A place for a program that adds `beats`. Where it is not free, its program gives it up:
    /// only to one that is clearly louder, so that two alike don't take it from each other by
    /// turns. A loud one gets room around it, else two hills become one.
    fn find_place(&mut self, loads: &[Load], beats: f32) -> Option<usize> {
        let adds: HashMap<&str, f32> = loads.iter().map(|l| (&*l.name, l.beats())).collect();
        let mut held = [None; PLACES];
        for (name, &(place, _)) in &self.places {
            held[place] = Some(adds.get(&**name).copied().unwrap_or(0.0));
        }
        let open = |place: &usize| held[*place].is_none_or(|least| beats >= least * 2.0 + 0.5);
        let room = |place: usize| {
            let loud = (0..PLACES).filter(|&other| held[other].is_some_and(|adds| adds >= LOUD));
            let off = loud.map(|other| (middle_of(other) - middle_of(place)).abs());
            // so far away is far enough: then nearer to the middle is better
            off.fold(ROOM, f32::min)
        };
        let place = if beats >= LOUD {
            // where one has just gone quiet its ridge is still to be seen: free ones come first
            let free = |place: usize| held[place].is_none();
            (0..PLACES)
                .rev()
                .filter(open)
                .max_by(|&a, &b| room(a).total_cmp(&room(b)).then(free(a).cmp(&free(b))))
        } else {
            let adds = |place: usize| held[place].unwrap_or(-1.0);
            (0..PLACES).filter(open).min_by(|&a, &b| adds(a).total_cmp(&adds(b)))
        }?;
        self.places.retain(|_, (other, _)| *other != place);
        Some(place)
    }

    fn give_places(&mut self, loads: &[Load]) {
        self.places.values_mut().for_each(|(_, since)| *since += 1);
        // a place is free once nothing of its program is left on the field
        self.places.retain(|_, (_, since)| *since <= LINES);
        self.settle(loads);
    }

    /// Finds a place for each that rises and has none.
    fn settle(&mut self, loads: &[Load]) {
        let mut rising: Vec<&Load> = loads.iter().filter(|load| load.beats() >= LEAST).collect();
        rising.sort_by(|a, b| b.share.total_cmp(&a.share));
        for load in rising {
            if let Some((_, since)) = self.places.get_mut(&load.name) {
                *since = 0;
                continue;
            }
            if let Some(place) = self.find_place(loads, load.beats()) {
                self.places.insert(load.name.clone(), (place, 0));
            }
        }
    }
}

/// Lets the line rise where a program is: a peak for each of its processes, the busiest in the
/// middle, so that a program looks like what it is made of.
fn raise(heights: &mut [f32], load: &Load, middle: f32) {
    let step = SPREAD / PLACES as f32;
    let busy = load.busy.iter().filter(|share| **share > 0.0004);
    let most = load.busy.first().copied().unwrap_or(0.0).max(load.share / 9.0);
    if most <= 0.0 {
        return;
    }
    let whole = height(load.beats());
    let mut hill = |at: f32, wide: f32, high: f32| {
        let place = |at: f32| ((at * SAMPLES as f32) as isize).clamp(0, SAMPLES as isize) as usize;
        let (from, to) = (place(at - wide * 3.2), place(at + wide * 3.2));
        for (sample, line) in heights.iter_mut().enumerate().take(to).skip(from) {
            let off = ((sample as f32 + 0.5) / SAMPLES as f32 - at) / wide;
            let hill = high * (-off * off).exp();
            // two that meet make one ridge, not a tower
            *line = (*line * *line + hill * hill).sqrt();
        }
    };
    // the foot of all of it, and on that its processes
    hill(middle, step * (0.42 + 0.75 * whole), whole * 0.62);
    for (index, share) in busy.enumerate() {
        let side = if index.is_multiple_of(2) { -1.0 } else { 1.0 };
        let at = middle + side * index.div_ceil(2) as f32 * step * (0.20 + 0.16 * whole);
        let high = (share / most).min(1.0).powf(0.6) / (1.0 + index as f32 * 0.22);
        hill(at, step * (0.17 + 0.20 * whole), whole * 0.785 * high);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::Held;

    fn load(name: &str, shares: &[f32]) -> Load {
        Load {
            name: name.into(),
            share: shares.iter().sum(),
            held: Held::default(),
            count: shares.len(),
            busy: shares.to_vec(),
            traffic: None,
            parts: Vec::new(),
            trend: VecDeque::new(),
            jumped: false,
        }
    }

    fn high_at(line: &[f32], at: f32) -> f32 {
        line[(at * SAMPLES as f32) as usize]
    }

    #[test]
    fn a_program_rises_at_its_place_as_high_as_its_beats() {
        let mut ridges = Ridges::default();
        let loads = [load("large", &[0.5]), load("small", &[0.02]), load("still", &[0.0])];
        ridges.beat(&loads, 0.0);
        ridges.step(&loads, 10.0);
        let (large, small) = (ridges.place("large").unwrap(), ridges.place("small").unwrap());
        let line = &ridges.live;
        assert!((high_at(line, large) - height(65.0)).abs() < 0.05, "{}", high_at(line, large));
        assert!(high_at(line, small) > 0.1 && high_at(line, small) < high_at(line, large));
        assert_eq!(ridges.place("still"), None);
        assert_eq!((line[0], line[SAMPLES - 1]), (0.0, 0.0));
        assert_eq!(ridges.at(large).map(|name| &**name), Some("large"));
    }

    #[test]
    fn a_place_is_kept_until_the_program_is_off_the_field() {
        let mut ridges = Ridges::default();
        ridges.beat(&[load("a", &[0.5]), load("b", &[0.2])], 0.0);
        let (a, b) = (ridges.place("a"), ridges.place("b"));
        ridges.beat(&[load("b", &[0.9]), load("c", &[0.5])], 0.0);
        assert_eq!((ridges.place("a"), ridges.place("b")), (a, b));
        (0..LINES).for_each(|_| ridges.beat(&[load("b", &[0.9])], 0.0));
        assert_eq!((ridges.place("a"), ridges.place("b")), (None, b));
        assert_eq!(ridges.lines.len(), LINES);
        ridges.beat(&[load("d", &[0.5])], 0.0);
        assert_eq!(ridges.place("d"), a, "the free one nearest to the middle");
    }

    #[test]
    fn a_beat_leaves_behind_what_the_line_is_then() {
        let mut ridges = Ridges::default();
        let loads = [load("a", &[0.5])];
        ridges.beat(&loads, 0.0);
        ridges.step(&loads, 0.1);
        ridges.beat(&loads, 0.0);
        assert_eq!(ridges.lines[0].heights, ridges.live);
        ridges.step(&loads, 0.1);
        let place = ridges.place("a").unwrap();
        let [older, newer, now] =
            [&ridges.lines[1].heights, &ridges.lines[0].heights, &ridges.live]
                .map(|line| high_at(line, place));
        assert!(older < newer && newer < now, "it glides up: {older} {newer} {now}");
    }

    #[test]
    fn a_loud_program_takes_the_place_of_a_quiet_one_and_has_room() {
        let mut all: Vec<Load> =
            (0..PLACES).map(|i| load(&format!("p{i}"), &[0.002 + i as f32 * 0.0002])).collect();
        let mut ridges = Ridges::default();
        ridges.beat(&all, 0.0);
        all.push(load("as quiet", &[0.0025]));
        ridges.beat(&all, 0.0);
        assert_eq!(ridges.place("as quiet"), None, "one alike waits for a free place");
        for name in ["one", "two", "three"] {
            all.push(load(name, &[0.2]));
            ridges.beat(&all, 0.0);
        }
        let [one, two, three] = ["one", "two", "three"].map(|name| ridges.place(name).unwrap());
        assert_eq!(one, 0.5, "the first has the middle");
        for (a, b) in [(one, two), (one, three), (two, three)] {
            assert!((a - b).abs() >= ROOM, "{one} {two} {three}");
        }
        let was = [one, two, three];
        ridges.beat(&all, 0.0);
        assert_eq!(was, ["one", "two", "three"].map(|name| ridges.place(name).unwrap()));
        let quiet = (0..PLACES).filter(|i| ridges.place(&format!("p{i}")).is_some()).count();
        assert_eq!(quiet, PLACES - 3);
    }

    #[test]
    fn more_programs_than_places_is_no_panic() {
        let all: Vec<Load> = (0..60).map(|i| load(&format!("p{i}"), &[0.01; 30])).collect();
        let mut ridges = Ridges::default();
        ridges.beat(&all, 0.0);
        ridges.step(&all, 9.0);
        assert!(ridges.live.iter().all(|h| h.is_finite() && *h < 1.5));
    }
}
