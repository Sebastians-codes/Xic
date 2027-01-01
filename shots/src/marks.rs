//! What is drawn on a picture, in its own pixels. Pure.

use crate::pixels::Rgb;
use crate::view::{Area, At, holds, ordered};

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// From its tail to its tip.
    Arrow(Area),
    Box {
        corners: Area,
        /// Nothing below it is seen.
        is_full: bool,
    },
    Pen {
        way: Vec<At>,
        /// Wide, and what is below shows through.
        is_marker: bool,
    },
    Text {
        /// Its first corner.
        at: At,
        says: String,
        /// How wide and high it is, as the letters are.
        room: At,
    },
    /// What is below it can't be read any more.
    Blur(Area),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub what: What,
    pub color: Rgb,
    /// How wide its lines are. Letters are as large as goes with that.
    pub wide: f32,
}

/// What of a mark is in the hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Whole,
    /// One of its places: an end of an arrow, a corner of a box from the first around.
    Place(usize),
}

/// How high letters are that go with lines so wide.
pub fn letters(wide: f32) -> f32 {
    12.0 + wide * 5.0
}

/// The four corners around an area, from the first.
pub fn corners([a, b]: Area) -> [At; 4] {
    [a, [b[0], a[1]], b, [a[0], b[1]]]
}

/// How far a place is from the line between two others.
pub fn beside(at: At, [a, b]: Area) -> f32 {
    let along = [b[0] - a[0], b[1] - a[1]];
    let from = [at[0] - a[0], at[1] - a[1]];
    let long = along[0] * along[0] + along[1] * along[1];
    let part = match long > 0.0 {
        true => ((from[0] * along[0] + from[1] * along[1]) / long).clamp(0.0, 1.0),
        false => 0.0,
    };
    (from[0] - along[0] * part).hypot(from[1] - along[1] * part)
}

fn shift(at: &mut At, by: At) {
    at[0] += by[0];
    at[1] += by[1];
}

impl Mark {
    /// The places by which its shape is changed.
    pub fn places(&self) -> Vec<At> {
        match &self.what {
            What::Arrow(ends) => ends.to_vec(),
            What::Box { corners: area, .. } | What::Blur(area) => corners(ordered(*area)).to_vec(),
            What::Pen { .. } | What::Text { .. } => Vec::new(),
        }
    }

    /// The area it lies in, without the width of its lines.
    pub fn area(&self) -> Area {
        match &self.what {
            What::Arrow(area) | What::Box { corners: area, .. } | What::Blur(area) => {
                ordered(*area)
            }
            What::Pen { way, .. } => {
                let first = way.first().copied().unwrap_or_default();
                way.iter().fold([first, first], |[a, b], at| {
                    [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
                })
            }
            What::Text { at, room, .. } => [*at, [at[0] + room[0], at[1] + room[1]]],
        }
    }

    /// What one takes hold of at a place, where `near` is as far beside it as one may be.
    pub fn grip(&self, at: At, near: f32) -> Option<Grip> {
        let to = |place: &At| (place[0] - at[0]).hypot(place[1] - at[1]);
        let places = self.places();
        let nearest = places.iter().enumerate().min_by(|a, b| to(a.1).total_cmp(&to(b.1)));
        if let Some((nth, place)) = nearest
            && to(place) <= near * 1.5
        {
            return Some(Grip::Place(nth));
        }
        let around = |area: Area| {
            let c = corners(ordered(area));
            (0..4).any(|nth| beside(at, [c[nth], c[(nth + 1) % 4]]) <= near + self.wide / 2.0)
        };
        let on = match &self.what {
            What::Arrow(ends) => beside(at, *ends) <= near + self.wide,
            What::Box { corners, is_full } => {
                around(*corners) || *is_full && holds(ordered(*corners), at)
            }
            // one draws on what is blurred, so that it is taken by its edge alone
            What::Blur(area) => around(*area),
            What::Pen { way, is_marker } => {
                let wide = if *is_marker { self.wide * 2.0 } else { self.wide / 2.0 };
                way.windows(2).any(|two| beside(at, [two[0], two[1]]) <= near + wide)
            }
            What::Text { .. } => {
                let [a, b] = self.area();
                holds([a.map(|v| v - near), b.map(|v| v + near)], at)
            }
        };
        on.then_some(Grip::Whole)
    }

    /// Goes along with the hand that has `grip` of it, which went so far `by` and is `at` a place.
    pub fn pull(&mut self, grip: Grip, at: At, by: At) {
        let Grip::Place(nth) = grip else { return self.shift(by) };
        match &mut self.what {
            What::Arrow(ends) => ends[nth.min(1)] = at,
            What::Box { corners: area, .. } | What::Blur(area) => pull_corner(area, nth, at),
            What::Pen { .. } | What::Text { .. } => {}
        }
    }

    pub fn shift(&mut self, by: At) {
        match &mut self.what {
            What::Arrow(area) | What::Box { corners: area, .. } | What::Blur(area) => {
                area.iter_mut().for_each(|at| shift(at, by));
            }
            What::Pen { way, .. } => way.iter_mut().for_each(|at| shift(at, by)),
            What::Text { at, .. } => shift(at, by),
        }
    }

    /// Whether it is so small that nobody meant to draw it.
    pub fn is_slip(&self, least: f32) -> bool {
        let [a, b] = self.area();
        let [w, h] = [b[0] - a[0], b[1] - a[1]];
        match &self.what {
            What::Arrow(_) => w.hypot(h) < least * 2.0,
            What::Box { .. } | What::Blur(_) => w.min(h) < least,
            What::Pen { way, .. } => way.len() < 2,
            What::Text { says, .. } => says.trim().is_empty(),
        }
    }
}

/// Puts the `nth` corner of an area, from the first around, at a place. The one across stays. Where
/// it goes past that one the corners are in no order until somebody has them in it again.
pub fn pull_corner(area: &mut Area, nth: usize, at: At) {
    let [[x, y], [right, foot]] = *area;
    *area = match nth {
        0 => [at, [right, foot]],
        1 => [[x, at[1]], [at[0], foot]],
        2 => [[x, y], at],
        _ => [[at[0], y], [right, at[1]]],
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(what: What) -> Mark {
        Mark { what, color: [255, 0, 0], wide: 4.0 }
    }

    const AREA: Area = [[10.0, 10.0], [50.0, 30.0]];

    #[test]
    fn a_mark_is_taken_by_its_lines_and_its_ends() {
        let arrow = mark(What::Arrow([[10.0, 10.0], [110.0, 10.0]]));
        assert_eq!(arrow.grip([60.0, 15.0], 4.0), Some(Grip::Whole));
        assert_eq!(arrow.grip([60.0, 30.0], 4.0), None);
        assert_eq!(arrow.grip([108.0, 12.0], 4.0), Some(Grip::Place(1)));
        let outline = mark(What::Box { corners: AREA, is_full: false });
        assert_eq!(outline.grip([30.0, 20.0], 3.0), None, "inside one can draw");
        assert_eq!(outline.grip([30.0, 11.0], 3.0), Some(Grip::Whole));
        assert_eq!(outline.grip([50.0, 11.0], 3.0), Some(Grip::Place(1)));
        let full = mark(What::Box { corners: AREA, is_full: true });
        assert_eq!(full.grip([30.0, 20.0], 3.0), Some(Grip::Whole));
        assert_eq!(mark(What::Blur(AREA)).grip([30.0, 20.0], 3.0), None);
    }

    #[test]
    fn it_goes_along_with_the_hand() {
        let mut arrow = mark(What::Arrow([[0.0, 0.0], [10.0, 0.0]]));
        arrow.pull(Grip::Place(1), [20.0, 5.0], [10.0, 5.0]);
        assert_eq!(arrow.what, What::Arrow([[0.0, 0.0], [20.0, 5.0]]));
        arrow.pull(Grip::Whole, [0.0; 2], [1.0, 2.0]);
        assert_eq!(arrow.what, What::Arrow([[1.0, 2.0], [21.0, 7.0]]));
        for (nth, corner) in corners(AREA).into_iter().enumerate() {
            let mut area = AREA;
            pull_corner(&mut area, nth, [corner[0] + 1.0, corner[1] + 1.0]);
            assert_eq!(corners(area)[nth], [corner[0] + 1.0, corner[1] + 1.0]);
            assert_eq!(corners(area)[(nth + 2) % 4], corners(AREA)[(nth + 2) % 4], "across");
        }
    }

    #[test]
    fn what_nobody_meant_to_draw_is_known() {
        assert!(mark(What::Arrow([[0.0, 0.0], [3.0, 3.0]])).is_slip(4.0));
        assert!(!mark(What::Arrow([[0.0, 0.0], [30.0, 0.0]])).is_slip(4.0));
        assert!(mark(What::Blur([[0.0, 0.0], [30.0, 1.0]])).is_slip(4.0));
        let text = |says: &str| What::Text { at: [0.0; 2], says: says.into(), room: [0.0; 2] };
        assert!(mark(text("  ")).is_slip(4.0) && !mark(text("a")).is_slip(4.0));
    }
}
