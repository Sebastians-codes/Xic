//! The small pictures a clip's timeline is covered with. Those of one level
//! are of even parts of the clip, each half as long as one of the level
//! before. So a picture stays with its place in the clip, however the
//! timeline is moved, and is made once. Pure.

use std::collections::{HashMap, HashSet};

use super::*;
use crate::services::xlip::film::SMALL;
use crate::ui::render::film::Film;

/// No more are kept: 20 MB.
const MOST: usize = 240;
/// These levels have few enough to be kept for good. They stand in for what
/// is still to come.
const FEW: u8 = 4;
/// Asked for in one go.
const BATCH: u32 = 16;

/// The level and the number of one.
type Place = (u8, u32);

/// Pictures to be made, one after the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Batch {
    pub level: u8,
    pub first: u32,
    pub count: u32,
}

#[derive(Default)]
pub struct Reel {
    kept: HashMap<Place, Pixels>,
    /// Asked for, and none could be made.
    lacking: HashSet<Place>,
    /// What is on its way as that turn, and how many of it came.
    asked: Option<(u64, Batch, u32)>,
}

/// How long the part is that a picture of `level` stands for.
pub fn apart(level: u8, length: f64) -> f64 {
    length / (1u32 << level) as f64
}

/// The level whose pictures are no wider on a strip of `size` than one is that
/// has all of its height.
fn level(span: Span, length: f64, (w, h): (u32, u32)) -> u8 {
    let widest = h.max(1) as f64 * SMALL.0 as f64 / SMALL.1 as f64;
    let all = w as f64 * length / span.length();
    (all / widest).log2().ceil().clamp(0.0, 24.0) as u8
}

/// The first of `level` that `span` shows, and the one after the last.
fn in_sight(level: u8, span: Span, length: f64) -> (u32, u32) {
    let (each, last) = (apart(level, length), 1u32 << level);
    let first = ((span.0 / each) as u32).min(last - 1);
    (first, ((span.1 / each).ceil() as u32).clamp(first + 1, last))
}

impl Reel {
    /// What to look for next, for a strip of `size` that shows `span`: what is
    /// in sight, then what is beside it. `None` while that is on its way.
    #[cfg(test)]
    pub fn due(&self, span: Span, length: f64, size: (u32, u32)) -> Option<Batch> {
        self.lacks(span, length, size, false).or_else(|| self.lacks(span, length, size, true))
    }

    /// The same of what is in sight, or what is `beside` it.
    fn lacks(&self, span: Span, length: f64, size: (u32, u32), beside: bool) -> Option<Batch> {
        let level = level(span, length, size);
        let (a, b) = in_sight(level, span, length);
        let last = 1u32 << level;
        let lacks = |n: &u32| !self.kept.contains_key(&(level, *n)) && !self.lacking.contains(&(level, *n));
        let seen = (a..b).find(lacks);
        if let Some((_, asked, came)) = self.asked {
            let comes = asked.level == level && asked.first + came < b && asked.first + asked.count > a;
            if comes || seen.is_none() {
                return None;
            }
        }
        // Beside it only once less than half as much is there, and then all of
        // it: not one more program for each that comes into sight. It plays
        // towards what is after it.
        let (wide, near) = (b - a, (b - a).div_ceil(2));
        let after = || (b..(b + near).min(last)).find(lacks);
        let on = |first: u32| (first..last.min(first + BATCH.max(wide))).take_while(lacks).count() as u32;
        if seen.is_some() || !beside {
            return seen.map(|first| Batch { level, first, count: on(first) });
        }
        if let Some(first) = after() {
            return Some(Batch { level, first, count: on(first) });
        }
        let end = (a.saturating_sub(near)..a).rev().find(lacks)? + 1;
        let count = (end.saturating_sub(wide)..end).rev().take_while(lacks).count() as u32;
        Some(Batch { level, first: end - count, count })
    }

    pub fn asked(&mut self, turn: u64, batch: Batch) {
        self.asked = Some((turn, batch, 0));
    }

    /// The picture `n` came; those far from `span` are let go for it.
    pub fn put(&mut self, turn: u64, n: u32, px: Pixels, span: Span, length: f64, most: usize) {
        let Some((_, batch, came)) = self.asked.as_mut().filter(|a| a.0 == turn) else { return };
        *came = n + 1 - batch.first;
        let level = batch.level;
        self.kept.insert((level, n), px);
        if self.kept.len() > most {
            let middle = (span.0 + span.1) / 2.0;
            let far = |&(l, n): &Place| ((n as f64 + 0.5) * apart(l, length) - middle).abs() + if l == level { 0.0 } else { length };
            let gone = self.kept.keys().filter(|p| p.0 > FEW).max_by(|a, b| far(a).total_cmp(&far(b))).copied();
            gone.map(|p| self.kept.remove(&p));
        }
    }

    /// No more come for `turn`: what did not will not.
    pub fn over(&mut self, turn: u64) {
        if let Some((_, batch, came)) = self.asked.take_if(|a| a.0 == turn) {
            self.lacking.extend((batch.first + came..batch.first + batch.count).map(|n| (batch.level, n)));
        }
    }

    /// The one for that place, or until it is there one of a longer part that
    /// has it, or of a shorter one within it.
    fn at(&self, level: u8, n: u32) -> Option<&Pixels> {
        let longer = (0..=level).find_map(|up| self.kept.get(&(level - up, n >> up)));
        longer.or_else(|| (1..=3u8).find_map(|down| (n << down..(n + 1) << down).find_map(|n| self.kept.get(&(level + down, n)))))
    }

    /// The strip of `size` that shows `span`.
    pub fn film(&self, span: Span, length: f64, size: (u32, u32)) -> Film {
        let level = level(span, length, size);
        let (a, b) = in_sight(level, span, length);
        let px = |seconds: f64| (seconds / span.length() * size.0 as f64) as f32;
        let each = apart(level, length);
        Film { size: SMALL, from: px(a as f64 * each - span.0), wide: px(each), each: (a..b).map(|n| self.at(level, n).cloned()).collect() }
    }

    /// Whether all that `span` shows is there, or cannot be.
    #[cfg(test)]
    pub fn whole(&self, span: Span, length: f64, size: (u32, u32)) -> bool {
        let level = level(span, length, size);
        let (a, b) = in_sight(level, span, length);
        (a..b).all(|n| self.kept.contains_key(&(level, n)) || self.lacking.contains(&(level, n)))
    }
}

/// A part of a file on the strip.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub path: PathBuf,
    /// All of the file, and what of it is seen.
    pub length: f64,
    pub span: Span,
    /// Where on the strip, and how wide.
    pub x: u32,
    pub w: u32,
}

/// The pictures of every file the clip is put together of. Each keeps its
/// own, whatever comes before it and however often it is there.
#[derive(Default)]
pub struct Reels {
    of: HashMap<PathBuf, Reel>,
    /// Whose are on their way.
    asked: Option<PathBuf>,
}

impl Reels {
    /// Those of no other files.
    pub fn keep(&mut self, needed: impl Fn(&PathBuf) -> bool) {
        self.of.retain(|p, _| needed(p));
    }

    pub fn renamed(&mut self, from: &Path, to: &Path) {
        if let Some(reel) = self.of.remove(from) {
            self.of.insert(to.into(), reel);
        }
        if self.asked.as_deref() == Some(from) {
            self.asked = Some(to.into());
        }
    }

    /// What to look for next on a strip `h` high, and of what file: all that
    /// is in sight, then what is beside it. One is on its way at a time.
    pub fn due(&mut self, seen: &[Seen], h: u32) -> Option<(PathBuf, f64, Batch)> {
        let lacks = |reels: &Self, s: &Seen, beside: bool| {
            let reel = reels.of.get(&s.path);
            let batch = match reel {
                Some(reel) => reel.lacks(s.span, s.length, (s.w, h), beside),
                None => Reel::default().lacks(s.span, s.length, (s.w, h), beside),
            };
            batch.map(|b| (s.path.clone(), s.length, b))
        };
        if let Some(asked) = &self.asked {
            let mut its = seen.iter().filter(|s| s.path == *asked).peekable();
            let gone = its.peek().is_none();
            // Any part that still waits for some of it is worth it.
            if !gone && its.any(|s| lacks(self, s, false).is_none()) {
                return None;
            }
            if let Some(reel) = self.of.get_mut(asked) {
                reel.asked = None;
            }
            self.asked = None;
        }
        [false, true].into_iter().find_map(|beside| seen.iter().find_map(|s| lacks(self, s, beside)))
    }

    pub fn asked(&mut self, path: PathBuf, turn: u64, batch: Batch) {
        self.of.entry(path.clone()).or_default().asked(turn, batch);
        self.asked = Some(path);
    }

    pub fn put(&mut self, turn: u64, n: u32, px: Pixels, seen: &[Seen]) {
        let most = (MOST / self.of.len().max(1)).max(MOST / 6);
        let Some(path) = &self.asked else { return };
        let (Some(reel), Some(s)) = (self.of.get_mut(path), seen.iter().find(|s| s.path == *path)) else { return };
        reel.put(turn, n, px, s.span, s.length, most);
    }

    pub fn over(&mut self, turn: u64) {
        let Some(reel) = self.asked.as_ref().and_then(|p| self.of.get_mut(p)) else { return };
        reel.over(turn);
        if reel.asked.is_none() {
            self.asked = None;
        }
    }

    /// That part as the strip shows it.
    pub fn film(&self, s: &Seen, h: u32) -> Option<Film> {
        Some(self.of.get(&s.path)?.film(s.span, s.length, (s.w, h)))
    }

    #[cfg(test)]
    pub fn whole(&self, seen: &[Seen], h: u32) -> bool {
        seen.iter().all(|s| self.of.get(&s.path).is_some_and(|r| r.whole(s.span, s.length, (s.w, h))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(name: &str, span: Span, x: u32, w: u32) -> Seen {
        Seen { path: name.into(), length: LONG, span, x, w }
    }

    #[test]
    fn every_file_in_sight_gets_its_pictures_and_keeps_them_elsewhere() {
        let (mut reels, mut turn) = (Reels::default(), 0);
        let mut make = |reels: &mut Reels, seen: &[Seen]| {
            let mut all = Vec::new();
            while let Some((path, _, batch)) = reels.due(seen, 100) {
                turn += 1;
                reels.asked(path.clone(), turn, batch);
                assert_eq!(reels.due(seen, 100), None, "one at a time");
                for n in batch.first..batch.first + batch.count {
                    reels.put(turn, n, some(n), seen);
                }
                reels.over(turn);
                all.push((path.to_string_lossy().to_string(), batch));
            }
            all
        };
        let two = [seen("a", Span(0.0, 8.0), 0, 252), seen("b", Span(0.0, 24.0), 252, 756)];
        let first = make(&mut reels, &two);
        // What is in sight of both, before what is beside the first.
        assert_eq!(first.iter().map(|f| f.0.as_str()).collect::<Vec<_>>()[..2], ["a", "b"]);
        assert!(reels.whole(&two, 100));
        // They change places: all of it is there already.
        let swapped = [seen("b", Span(0.0, 24.0), 0, 756), seen("a", Span(0.0, 8.0), 756, 252)];
        assert_eq!(make(&mut reels, &swapped), []);
        assert_eq!(reels.film(&swapped[1], 100), reels.film(&two[0], 100));
    }

    #[test]
    fn a_file_that_is_out_of_sight_holds_up_no_other() {
        let mut reels = Reels::default();
        let (path, _, batch) = reels.due(&[seen("a", Span(0.0, LONG), 0, 1008)], 100).unwrap();
        reels.asked(path, 1, batch);
        let other = [seen("b", Span(0.0, LONG), 0, 1008)];
        assert_eq!(reels.due(&other, 100).unwrap().0, PathBuf::from("b"));
        reels.keep(|p| p.ends_with("b"));
        reels.put(1, 0, some(1), &other);
        assert!(reels.of.is_empty());
    }

    const SIZE: (u32, u32) = (1008, 100);
    const LONG: f64 = 32.0;

    fn some(c: u32) -> Pixels {
        Arc::new(vec![c])
    }

    /// Makes what is due until nothing is, and says what that was.
    fn make(reel: &mut Reel, span: Span, turn: &mut u64) -> Vec<Batch> {
        let mut all = Vec::new();
        while let Some(batch) = reel.due(span, LONG, SIZE) {
            *turn += 1;
            reel.asked(*turn, batch);
            for n in batch.first..batch.first + batch.count {
                reel.put(*turn, n, some(batch.level as u32 * 1000 + n), span, LONG, MOST);
            }
            reel.over(*turn);
            all.push(batch);
        }
        all
    }

    #[test]
    fn what_is_in_sight_is_made_first_then_what_is_next_to_it_and_once() {
        let (mut reel, mut turn) = (Reel::default(), 0);
        let all = make(&mut reel, Span(0.0, LONG), &mut turn);
        assert_eq!(all, [Batch { level: 3, first: 0, count: 8 }]);
        let close = make(&mut reel, Span(8.0, 12.0), &mut turn);
        // Half a second each: from 16 to 24, and as many on both sides.
        assert_eq!(close, [Batch { level: 6, first: 16, count: 16 }, Batch { level: 6, first: 8, count: 8 }]);
        assert_eq!(make(&mut reel, Span(8.1, 12.1), &mut turn), [], "a little on: all of it is there");
        // Played along, there is always some more, and few programs for it.
        let mut asked = 0;
        for n in 0..160 {
            let span = Span(8.0 + n as f64 * 0.1, 12.0 + n as f64 * 0.1);
            assert!(n == 0 || reel.whole(span, LONG, SIZE), "{span:?}");
            asked += make(&mut reel, span, &mut turn).len();
        }
        assert!(asked <= 3, "{asked}");
        assert_eq!(make(&mut reel, Span(0.0, LONG), &mut turn), []);
    }

    #[test]
    fn pictures_go_along_with_the_clip_and_are_never_black() {
        let (mut reel, mut turn) = (Reel::default(), 0);
        make(&mut reel, Span(0.0, LONG), &mut turn);
        // Closer, the longer part's picture is shown until its own is there.
        let film = reel.film(Span(8.0, 12.0), LONG, SIZE);
        assert_eq!(film.each, vec![Some(some(3002)); 8]);
        make(&mut reel, Span(8.0, 12.0), &mut turn);
        let film = |span| reel.film(span, LONG, SIZE);
        let there = film(Span(8.0, 12.0));
        assert_eq!((there.from, there.wide, there.each.len()), (0.0, 126.0, 8));
        assert_eq!(there.each[1], Some(some(6017)));
        // A quarter of a second on is half a picture; it is still the same.
        let on = film(Span(8.25, 12.25));
        assert_eq!((on.from, on.wide, on.each.len()), (-63.0, 126.0, 9));
        assert_eq!(on.each[1], there.each[1]);
    }

    #[test]
    fn what_cannot_be_made_is_not_asked_for_again() {
        let mut reel = Reel::default();
        let (all, batch) = (Span(0.0, LONG), Batch { level: 3, first: 0, count: 8 });
        assert_eq!(reel.due(all, LONG, SIZE), Some(batch));
        reel.asked(1, batch);
        assert_eq!(reel.due(all, LONG, SIZE), None, "it is on its way");
        reel.put(1, 0, some(1), all, LONG, MOST);
        reel.over(7);
        assert!(!reel.whole(all, LONG, SIZE), "that was another turn's end");
        reel.over(1);
        assert!(reel.whole(all, LONG, SIZE));
        assert_eq!(reel.due(all, LONG, SIZE), None);
    }

    #[test]
    fn what_is_no_longer_in_sight_makes_way_for_what_is() {
        let mut reel = Reel::default();
        reel.asked(1, reel.due(Span(0.0, 4.0), LONG, SIZE).unwrap());
        assert_eq!(reel.due(Span(1.0, 5.0), LONG, SIZE), None, "some of it still is");
        assert_eq!(reel.due(Span(20.0, 24.0), LONG, SIZE), Some(Batch { level: 6, first: 40, count: 16 }));
    }

    #[test]
    fn no_more_are_kept_than_fit_and_the_longest_parts_stay() {
        let (mut reel, mut turn) = (Reel::default(), 0);
        make(&mut reel, Span(0.0, LONG), &mut turn);
        for at in 0..60 {
            make(&mut reel, Span(at as f64 * 0.5, at as f64 * 0.5 + 0.5), &mut turn);
        }
        assert_eq!(reel.kept.len(), MOST);
        assert!(reel.whole(Span(29.5, 30.0), LONG, SIZE) && reel.whole(Span(0.0, LONG), LONG, SIZE));
    }
}
