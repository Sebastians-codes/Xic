//! What is pulled by hand on the timeline: a part to another place among the
//! others, an edge of what was cut out, and for how long two parts are seen
//! together. Pure.

use std::path::Path;

use super::edit::{Cut, Edit, Source, LEAST};
use super::join::{Way, TAKES};

/// What is this near to something is there.
const NEAR: f64 = 0.008;

impl Edit {
    /// Where what is from `a` to `b` can go to, in order: before a part that
    /// is before it, or after one that is after it.
    pub fn places(&self, (a, b): (f64, f64)) -> Vec<f64> {
        let mut apart = self.clone();
        for at in [a, b] {
            apart.split(at);
        }
        let parts = apart.parts();
        let before = parts.iter().filter(|p| p.1 <= a + NEAR).map(|p| p.0);
        before.chain(parts.iter().filter(|p| p.0 >= b - NEAR).map(|p| p.1)).collect()
    }

    /// The one of those that is meant with the pointer at `at`; `None` nearer
    /// to where it is.
    pub fn place_near(&self, (a, b): (f64, f64), at: f64) -> Option<f64> {
        let far = |p: &f64| (p - at).abs();
        let nearest = self.places((a, b)).into_iter().min_by(|p, q| far(p).total_cmp(&far(q)))?;
        (!(a..=b).contains(&at) && far(&nearest) < far(&a).min(far(&b))).then_some(nearest)
    }

    /// What is from `a` to `b` goes to `to`, which is one of its `places`.
    /// How parts give way to each other at a place stays as it is. Returns
    /// where it is then.
    pub fn carry(&mut self, clip: (&Path, &Source), (a, b): (f64, f64), to: f64) -> Option<(f64, f64)> {
        let (mut new, mut now, later) = (self.clone(), (a, b), to > a);
        let on_the_way = |p: &(f64, f64)| if later { p.1 <= to + NEAR } else { p.0 >= to - NEAR };
        while new.beside(now, later).filter(on_the_way).is_some() {
            now = new.swap(clip, now, later)?;
        }
        (now != (a, b)).then(|| {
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
        Source { length, w: 1280, h: 800, tracks: vec!["Game".into()], all: false, plain: false, bytes: 1_000_000 }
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
        assert_eq!(edit.places((10.0, 20.0)), [0.0, 30.0, 40.0]);
        for (part, to, then, now) in [(0.0, 40.0, "bcda", 30.0), (0.0, 30.0, "bcad", 20.0), (30.0, 0.0, "dabc", 0.0), (20.0, 10.0, "acbd", 10.0)] {
            let mut moved = edit.clone();
            assert_eq!(moved.carry(clip, (part, part + 10.0), to), Some((now, now + 10.0)));
            assert_eq!((order(&moved).as_str(), ways(&moved)), (then, ways(&edit)));
        }
    }

    #[test]
    fn the_place_that_is_meant_is_the_one_nearest_to_the_pointer() {
        let (edit, _) = four();
        let near = |at| edit.place_near((10.0, 20.0), at);
        assert_eq!([2.0, 27.0, 34.0, 39.0].map(near), [Some(0.0), Some(30.0), Some(30.0), Some(40.0)]);
        // Over itself, and just beside, it stays.
        assert_eq!([12.0, 9.0, 24.0].map(near), [None; 3]);
        let mut same = edit.clone();
        assert_eq!(same.carry((Path::new("/a"), &own(10.0)), (10.0, 20.0), 10.0), None);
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
