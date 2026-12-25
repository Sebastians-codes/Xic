//! What is pulled by hand on the timeline: a part to another place among the
//! others, an edge of what was cut out, and for how long two parts are seen
//! together. Pure.

use std::path::Path;

use super::edit::{Cut, Edit, Source, LEAST};
use super::join::{Way, TAKES};

/// What is this near to something is there.
const NEAR: f64 = 0.008;

impl Edit {
    /// Where these parts can go to: before a part that one of them is after,
    /// and after one that one of them is before.
    fn ways_out(&self, these: &[(f64, f64)]) -> (Vec<f64>, Vec<f64>) {
        let mut apart = self.clone();
        for (a, b) in these {
            apart.split(*a);
            apart.split(*b);
        }
        let mut others = apart.parts();
        others.retain(|p| !these.iter().any(|q| q.0 - NEAR <= p.0 && p.1 <= q.1 + NEAR));
        let before = others.iter().filter(|p| these.iter().any(|q| q.0 >= p.1 - NEAR)).map(|p| p.0);
        let after = others.iter().filter(|p| these.iter().any(|q| q.1 <= p.0 + NEAR)).map(|p| p.1);
        (before.collect(), after.collect())
    }

    /// All of those places, in order.
    pub fn places(&self, these: &[(f64, f64)]) -> Vec<f64> {
        let (mut all, after) = self.ways_out(these);
        all.extend(after);
        all.sort_by(f64::total_cmp);
        all.dedup_by(|b, a| *b - *a < NEAR);
        all
    }

    /// The one of those that is meant with the pointer at `at`; `None` nearer
    /// to where they are.
    pub fn place_near(&self, these: &[(f64, f64)], at: f64) -> Option<f64> {
        let far = |p: &f64| (p - at).abs();
        let places = self.places(these);
        let nearest = places.iter().copied().min_by(|p, q| far(p).total_cmp(&far(q)))?;
        // (An edge of one of them may be such a place for the others.)
        let own = these.iter().flat_map(|p| [p.0, p.1]).filter(|e| !places.iter().any(|p| (p - e).abs() < NEAR));
        let over = these.iter().any(|p| (p.0..=p.1).contains(&at));
        (!over && own.into_iter().all(|e| far(&nearest) < far(&e))).then_some(nearest)
    }

    /// The place before the part that is before all of these, or after the one
    /// that is after them. Where there is none, but one between them, they
    /// come together there.
    pub fn step(&self, these: &[(f64, f64)], later: bool) -> Option<f64> {
        let (first, last) = (these.first()?.0, these.last()?.1);
        let (before, after) = self.ways_out(these);
        match later {
            true => after.iter().find(|p| **p > last + NEAR).or(after.last()).copied(),
            false => before.iter().rfind(|p| **p < first - NEAR).or(before.first()).copied(),
        }
    }

    /// The cuts where one of these parts follows another part or gives way to
    /// one.
    pub fn meetings(&self, these: &[(f64, f64)]) -> Vec<usize> {
        let at = |cut: &Cut| these.iter().any(|p| (p.1 - cut.from).abs() < NEAR || (p.0 - cut.to).abs() < NEAR);
        (0..self.cuts.len()).filter(|k| at(&self.cuts[*k])).collect()
    }

    /// These parts, in order, go to `to`, which is one of their `places`, one
    /// after the other. How parts give way to each other at a place stays as
    /// it is. Returns where they are then.
    pub fn carry(&mut self, clip: (&Path, &Source), these: &[(f64, f64)], to: f64) -> Option<Vec<(f64, f64)>> {
        let (mut new, mut now) = (self.clone(), these.to_vec());
        // Those before it from the last on, each up to the one that went.
        let mut edge = to;
        for part in now.iter_mut().rev().filter(|p| p.1 <= to + NEAR) {
            while new.beside(*part, true).is_some_and(|p| p.1 <= edge + NEAR) {
                *part = new.swap(clip, *part, true)?;
            }
            edge = part.0;
        }
        let mut edge = to;
        for part in now.iter_mut().filter(|p| p.0 >= to - NEAR) {
            while new.beside(*part, false).is_some_and(|p| p.0 >= edge - NEAR) {
                *part = new.swap(clip, *part, false)?;
            }
            edge = part.1;
        }
        (now != these).then(|| {
            *self = new;
            now
        })
    }

    /// The part before the cut `k` ends at `at`, or with `start` false the one
    /// after it starts there. Neither goes past where one file follows
    /// another: what is there would be of the other one.
    pub fn pull_cut(&mut self, k: usize, start: bool, at: f64) {
        let Some(&cut) = self.cuts.get(k) else { return };
        let before = k.checked_sub(1).and_then(|k| self.cuts.get(k)).map_or(self.start, |c| c.to.max(self.start)) + LEAST;
        let after = self.cuts.get(k + 1).map_or(self.end, |c| c.from.min(self.end)) - LEAST;
        let seam = self.seams().into_iter().find(|s| (cut.from - NEAR..=cut.to + NEAR).contains(s));
        let seam = seam.map(|s| s.clamp(cut.from, cut.to));
        match start {
            true => self.cuts[k].from = at.max(before.min(cut.from)).min(seam.unwrap_or(cut.to)),
            false => self.cuts[k].to = at.min(after.max(cut.to)).max(seam.unwrap_or(cut.from)),
        }
    }

    /// The split `k` at `seam` is pulled to `at`: what is between is cut out.
    pub fn pull_split(&mut self, k: usize, seam: f64, at: f64) {
        if let Some(cut) = self.cuts.get_mut(k) {
            (cut.from, cut.to) = (seam, seam);
            self.pull_cut(k, at < seam, at);
        }
    }

    /// For each cut, how much of what is before it and of what is after it is
    /// seen together, in the clip's own time.
    pub fn overlaps(&self) -> Vec<(f64, f64)> {
        let pieces = self.joined();
        let of = |cut: &Cut| {
            let next = pieces.iter().position(|p| p.pace.from >= cut.to - 1e-6).filter(|_| cut.way != Way::Cut)?;
            let (last, next) = (pieces.get(next.checked_sub(1)?)?, pieces[next]);
            Some((next.over * last.pace.speed, next.over * next.pace.speed))
        };
        self.cuts.iter().map(|c| of(c).unwrap_or_default()).collect()
    }

    /// The sides of the cut `k` are seen together for `wanted` seconds of what
    /// is made, or for as long as they can be. For none, one follows the other
    /// at once.
    pub fn overlap(&mut self, k: usize, wanted: f64) {
        let Some(cut) = self.cuts.get_mut(k) else { return };
        cut.takes = (wanted.max(0.0) * 10.0).round().min(TAKES[TAKES.len() - 1] as f64) as u32;
        cut.way = match (cut.takes, cut.way) {
            (0, _) => Way::Cut,
            (_, Way::Cut) => Way::Fade,
            (_, way) => way,
        };
        let from = cut.to;
        if cut.takes == 0 {
            // As a new one would be.
            cut.takes = 5;
            return;
        }
        let over = self.joined().iter().find(|p| p.pace.from >= from - 1e-6).map_or(0.0, |p| p.over);
        let takes = &mut self.cuts[k].takes;
        *takes = (*takes).min((over * 10.0 + 1e-6).floor() as u32).max(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(length: f64) -> Source {
        Source { length, w: 1280, h: 800, tracks: vec!["Game".into()], all: false, mixed: false, plain: false, rate: 60, bytes: 1_000_000 }
    }

    /// Four clips of 10 s, each fading into the next.
    fn four() -> (Edit, Source) {
        let of = own(10.0);
        let mut edit = Edit::none(&of);
        for name in ["/b", "/c", "/d"] {
            assert!(edit.append_edited((Path::new("/a"), &of), Path::new(name), &of, None));
        }
        (edit, of)
    }

    fn order(edit: &Edit) -> String {
        edit.shots.iter().map(|s| s.path.to_str().unwrap().trim_start_matches('/')).collect()
    }

    #[test]
    fn a_part_goes_to_any_place_and_the_fades_stay_where_they_are() {
        let (edit, of) = four();
        let clip = (Path::new("/a"), &of);
        let ways = |e: &Edit| e.cuts.iter().map(|c| (c.from, c.way)).collect::<Vec<_>>();
        assert_eq!(edit.places(&[(10.0, 20.0)]), [0.0, 30.0, 40.0]);
        for (part, to, then, now) in [(0.0, 40.0, "bcda", 30.0), (0.0, 30.0, "bcad", 20.0), (30.0, 0.0, "dabc", 0.0), (20.0, 10.0, "acbd", 10.0)] {
            let mut moved = edit.clone();
            assert_eq!(moved.carry(clip, &[(part, part + 10.0)], to), Some(vec![(now, now + 10.0)]));
            assert_eq!((order(&moved).as_str(), ways(&moved)), (then, ways(&edit)));
        }
    }

    /// The parts by their names.
    fn these(names: &str) -> Vec<(f64, f64)> {
        names.bytes().map(|n| (n - b'a') as f64 * 10.0).map(|at| (at, at + 10.0)).collect()
    }

    #[test]
    fn several_parts_go_to_a_place_together_and_the_fades_stay_where_they_are() {
        let (edit, of) = four();
        let ways = |e: &Edit| e.cuts.iter().map(|c| (c.from, c.way)).collect::<Vec<_>>();
        for (names, to, then) in [("ab", 40.0, "cdab"), ("cd", 0.0, "cdab"), ("ac", 40.0, "bdac"), ("bd", 0.0, "bdac"), ("ac", 20.0, "bacd"), ("ac", 10.0, "acbd"), ("ad", 30.0, "bcad"), ("ad", 20.0, "badc"), ("bcd", 0.0, "bcda")] {
            let mut moved = edit.clone();
            let now = moved.carry((Path::new("/a"), &of), &these(names), to).unwrap();
            assert_eq!((order(&moved).as_str(), ways(&moved)), (then, ways(&edit)), "{names} to {to}");
            // Where they are said to be, they are.
            let there: String = now.iter().map(|p| order(&moved).as_bytes()[(p.0 / 10.0).round() as usize] as char).collect();
            assert_eq!(there, names);
        }
        let mut same = edit.clone();
        assert!(same.carry((Path::new("/a"), &of), &these("bc"), 10.0).is_none() && same == edit);
    }

    #[test]
    fn several_parts_have_places_beside_and_between_them() {
        let (edit, _) = four();
        for (names, places) in [("ab", vec![30.0, 40.0]), ("ac", vec![10.0, 20.0, 40.0]), ("bd", vec![0.0, 20.0, 30.0]), ("abcd", vec![])] {
            assert_eq!(edit.places(&these(names)), places, "{names}");
        }
        let near = |names, at| edit.place_near(&these(names), at);
        // Over the one between them, the nearer of its sides.
        assert_eq!([12.0, 17.0, 5.0, 25.0, 33.0, 38.0].map(|at| near("ac", at)), [Some(10.0), Some(20.0), None, None, None, Some(40.0)]);
        let step = |names, later| edit.step(&these(names), later);
        assert_eq!(["ab", "bd", "cd", "ac", "abcd"].map(|n| (step(n, false), step(n, true))), [(None, Some(30.0)), (Some(0.0), Some(30.0)), (Some(10.0), None), (Some(10.0), Some(40.0)), (None, None)]);
    }

    #[test]
    fn where_parts_begin_and_end_is_known_past_what_is_cut_out() {
        let (mut edit, of) = four();
        edit.cut(18.0, 23.0);
        let parts = edit.parts();
        assert_eq!(edit.meetings(&parts[1..2]), [0, 1]);
        assert_eq!(edit.meetings(&[parts[0], parts[3]]), [0, 2]);
        // What is cut out between two places stays between them.
        let now = edit.carry((Path::new("/a"), &of), &[parts[0], parts[2]], parts[3].1).unwrap();
        assert!((now[1].1 - 40.0).abs() < 0.01 && (now[0].1 - now[1].0).abs() < 0.01, "{now:?}");
        assert_eq!(edit.parts().len(), 4);
    }

    #[test]
    fn the_place_that_is_meant_is_the_one_nearest_to_the_pointer() {
        let (edit, _) = four();
        let near = |at| edit.place_near(&[(10.0, 20.0)], at);
        assert_eq!([2.0, 27.0, 34.0, 39.0].map(near), [Some(0.0), Some(30.0), Some(30.0), Some(40.0)]);
        // Over itself, and just beside, it stays.
        assert_eq!([12.0, 9.0, 24.0].map(near), [None; 3]);
        let mut same = edit.clone();
        assert_eq!(same.carry((Path::new("/a"), &own(10.0)), &[(10.0, 20.0)], 10.0), None);
        assert_eq!(same, edit);
    }

    #[test]
    fn the_edges_of_a_cut_are_pulled_but_not_into_what_is_beside_it() {
        let mut edit = Edit::none(&own(30.0));
        edit.cut(10.0, 12.0);
        edit.cut(20.0, 21.0);
        let mut pull = |k, start, at| {
            edit.pull_cut(k, start, at);
            (edit.cuts[k].from, edit.cuts[k].to)
        };
        assert_eq!(pull(0, true, 8.0), (8.0, 12.0));
        assert_eq!(pull(0, false, 15.0), (8.0, 15.0));
        assert_eq!(pull(0, false, 25.0), (8.0, 20.0 - LEAST));
        assert_eq!(pull(1, true, 3.0), (20.0 - LEAST + LEAST, 21.0));
        assert_eq!(pull(0, true, -4.0), (LEAST, 20.0 - LEAST));
        // Closed, it is a split.
        assert_eq!(pull(1, false, 2.0), (20.0, 20.0));
        assert!(edit.cuts[1].is_split());
    }

    #[test]
    fn where_two_files_meet_either_is_made_shorter_and_none_of_the_other_is_brought_back() {
        let (mut edit, _) = four();
        edit.pull_split(0, 10.0, 7.0);
        assert_eq!((edit.cuts[0].from, edit.cuts[0].to), (7.0, 10.0));
        // The same pull goes on to the other side.
        edit.pull_split(0, 10.0, 12.5);
        assert_eq!((edit.cuts[0].from, edit.cuts[0].to), (10.0, 12.5));
        edit.pull_cut(0, false, 4.0);
        assert_eq!((edit.cuts[0].from, edit.cuts[0].to), (10.0, 10.0));
        assert_eq!(edit.cuts[0].way, Way::Fade);
    }

    #[test]
    fn two_parts_are_seen_together_as_long_as_is_asked_and_fits() {
        let mut edit = Edit::none(&own(30.0));
        edit.cut(10.0, 12.0);
        edit.pace(12.0, 20.0, 2.0);
        edit.overlap(0, 1.5);
        assert_eq!((edit.cuts[0].way, edit.cuts[0].takes), (Way::Fade, 15));
        // Of the faster side more of the clip is in it.
        assert_eq!(edit.overlaps(), [(1.5, 3.0)]);
        // No more than leaves some of the shorter, which is 4 s then.
        edit.overlap(0, 9.0);
        assert_eq!(edit.cuts[0].takes, 18);
        edit.cuts[0].way = Way::Wipe;
        edit.overlap(0, 0.4);
        assert_eq!((edit.cuts[0].way, edit.cuts[0].takes), (Way::Wipe, 4));
        edit.overlap(0, 0.01);
        assert_eq!((edit.cuts[0].way, edit.overlaps()), (Way::Cut, vec![(0.0, 0.0)]));
    }
}
