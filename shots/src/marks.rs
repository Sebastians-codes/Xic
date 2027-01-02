//! What is drawn on a picture, in its own pixels. Pure.

use crate::draw::from_oval;
use crate::letters::Script;
use crate::pixels::Rgb;
use crate::shape::around;
use crate::view::{Area, At, holds, ordered};

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// From its tail to its tip.
    Arrow(Area),
    Line(Area),
    Box(Area),
    Oval(Area),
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
        script: Script,
    },
    /// A figure in a disc around a place: what to look at first, and then.
    Number(At, u32),
    /// What is below it can't be read any more.
    Blur(Area),
    /// All around it is darker.
    Spot(Area),
    /// What is at a place, seen larger at another.
    Zoom {
        from: At,
        to: At,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub what: What,
    pub color: Rgb,
    /// How wide its lines are. All else that has a size goes with that.
    pub wide: f32,
    /// It is drawn in the other way there is for it: full, dashed, on a plate.
    pub is_other: bool,
}

/// What of a mark is in the hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Whole,
    /// One of its places: an end of an arrow, a corner of a box from the first around. What has a
    /// size of its own, as a text does, gets larger and smaller by them.
    Place(usize),
}

/// How high letters are that go with lines so wide.
pub fn letters(wide: f32) -> f32 {
    12.0 + wide * 5.0
}

/// The other way round: the lines that go with letters so high.
fn beside_letters(high: f32) -> f32 {
    ((high - 12.0) / 5.0).max(0.0)
}

/// How far the disc of a number reaches, for the height of its letters.
const DISC: f32 = 0.68;

pub fn disc(wide: f32) -> f32 {
    letters(wide) * DISC
}

/// How far a lens does.
pub fn lens(wide: f32) -> f32 {
    24.0 + wide * 18.0
}

fn beside_lens(round: f32) -> f32 {
    ((round - 24.0) / 18.0).max(0.0)
}

/// How many times as large one sees through it.
pub fn times(is_other: bool) -> f32 {
    if is_other { 4.0 } else { 2.0 }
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

fn far([x, y]: At, at: At) -> f32 {
    (x - at[0]).hypot(y - at[1])
}

/// The area that reaches so far around a place.
fn about(at: At, far: f32) -> Area {
    [at.map(|v| v - far), at.map(|v| v + far)]
}

fn middle([a, b]: Area) -> At {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

impl Mark {
    /// The places by which its shape is changed.
    pub fn places(&self) -> Vec<At> {
        match &self.what {
            What::Arrow(ends) | What::Line(ends) => ends.to_vec(),
            What::Box(area) | What::Oval(area) | What::Blur(area) | What::Spot(area) => {
                corners(ordered(*area)).to_vec()
            }
            What::Zoom { from, to } => {
                let rim = lens(self.wide) * std::f32::consts::FRAC_1_SQRT_2;
                vec![*from, *to, to.map(|v| v + rim)]
            }
            What::Text { .. } | What::Number(..) => corners(self.area()).to_vec(),
            What::Pen { .. } => Vec::new(),
        }
    }

    /// The area it lies in, without the width of its lines.
    pub fn area(&self) -> Area {
        match &self.what {
            What::Arrow(area)
            | What::Line(area)
            | What::Box(area)
            | What::Oval(area)
            | What::Blur(area)
            | What::Spot(area) => ordered(*area),
            What::Pen { way, .. } => {
                let first = way.first().copied().unwrap_or_default();
                way.iter().fold([first, first], |[a, b], at| {
                    [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
                })
            }
            What::Text { at, room, .. } => [*at, [at[0] + room[0], at[1] + room[1]]],
            What::Number(at, _) => about(*at, disc(self.wide)),
            What::Zoom { to, .. } => about(*to, lens(self.wide)),
        }
    }

    /// What one takes hold of at a place, where `near` is as far beside it as one may be.
    pub fn grip(&self, at: At, near: f32) -> Option<Grip> {
        let places = self.places();
        if let What::Zoom { from, to } = self.what {
            let round = lens(self.wide);
            let looked_at = round / times(self.is_other);
            return match () {
                // where it is looked at is easily below the lens, and then is taken first
                () if far(from, at) <= near * 1.5 => Some(Grip::Place(0)),
                () if far(places[2], at) <= near * 1.5 => Some(Grip::Place(2)),
                () if far(to, at) <= round + near => Some(Grip::Place(1)),
                () if (far(from, at) - looked_at).abs() <= near => Some(Grip::Place(0)),
                () => None,
            };
        }
        // a small text has to be taken by its middle too, and not by its corners alone
        let reach = match &self.what {
            What::Text { .. } | What::Number(..) if holds(self.area(), at) => {
                let [a, b] = self.area();
                (near * 1.5).min((b[0] - a[0]).min(b[1] - a[1]) / 4.0)
            }
            _ => near * 1.5,
        };
        let nearest =
            places.iter().enumerate().min_by(|a, b| far(*a.1, at).total_cmp(&far(*b.1, at)));
        if let Some((nth, place)) = nearest
            && far(*place, at) <= reach
        {
            return Some(Grip::Place(nth));
        }
        let along = near + self.wide / 2.0;
        let around = |area: Area| {
            let c = corners(ordered(area));
            (0..4).any(|nth| beside(at, [c[nth], c[(nth + 1) % 4]]) <= along)
        };
        let on = match &self.what {
            What::Arrow(ends) => beside(at, *ends) <= near + self.wide,
            What::Line(ends) => beside(at, *ends) <= along,
            What::Box(area) => around(*area) || self.is_other && holds(ordered(*area), at),
            What::Oval(area) => {
                let off = from_oval(at, ordered(*area));
                off.abs() <= along || self.is_other && off < 0.0
            }
            // one draws on what is blurred or lit, so that it is taken by its edge alone
            What::Blur(area) => around(*area),
            What::Spot(area) if self.is_other => from_oval(at, ordered(*area)).abs() <= along,
            What::Spot(area) => around(*area),
            What::Pen { way, is_marker } => {
                let wide = if *is_marker { self.wide * 2.0 } else { self.wide / 2.0 };
                way.windows(2).any(|two| beside(at, [two[0], two[1]]) <= near + wide)
            }
            What::Number(middle, _) => far(*middle, at) <= disc(self.wide) + near,
            What::Text { .. } => {
                let [a, b] = self.area();
                holds([a.map(|v| v - near), b.map(|v| v + near)], at)
            }
            What::Zoom { .. } => false,
        };
        on.then_some(Grip::Whole)
    }

    /// Goes along with the hand that has `grip` of it, which went so far `by` and is `at` a place.
    pub fn pull(&mut self, grip: Grip, at: At, by: At) {
        let Grip::Place(nth) = grip else { return self.shift(by) };
        match &mut self.what {
            What::Arrow(ends) | What::Line(ends) => ends[nth.min(1)] = at,
            What::Box(area) | What::Oval(area) | What::Blur(area) | What::Spot(area) => {
                pull_corner(area, nth, at);
            }
            What::Zoom { from, .. } if nth == 0 => shift(from, by),
            What::Zoom { to, .. } if nth == 1 => shift(to, by),
            What::Zoom { to, .. } => self.wide = beside_lens(far(*to, at)),
            What::Number(middle, _) => {
                let round = (at[0] - middle[0]).abs().max((at[1] - middle[1]).abs());
                self.wide = beside_letters(round / DISC);
            }
            What::Text { at: first, room, .. } => {
                let all = corners([*first, [first[0] + room[0], first[1] + room[1]]]);
                let (corner, across) = (all[nth % 4], all[(nth + 2) % 4]);
                // as far as the hand is along the way from the corner across to this one
                let way = [corner[0] - across[0], corner[1] - across[1]];
                let hand = [at[0] - across[0], at[1] - across[1]];
                let long = (way[0] * way[0] + way[1] * way[1]).max(f32::MIN_POSITIVE);
                let part = (hand[0] * way[0] + hand[1] * way[1]) / long;
                let high = letters(self.wide);
                self.wide = beside_letters(high * part);
                let grows = letters(self.wide) / high;
                *room = room.map(|v| v * grows);
                // that one stays where it is
                let is_first = [nth % 4 == 0 || nth % 4 == 3, nth % 4 < 2];
                *first = [0, 1].map(|side| match is_first[side] {
                    true => across[side] - room[side],
                    false => across[side],
                });
            }
            What::Pen { .. } => {}
        }
    }

    pub fn shift(&mut self, by: At) {
        match &mut self.what {
            What::Arrow(area)
            | What::Line(area)
            | What::Box(area)
            | What::Oval(area)
            | What::Blur(area)
            | What::Spot(area) => area.iter_mut().for_each(|at| shift(at, by)),
            What::Pen { way, .. } => way.iter_mut().for_each(|at| shift(at, by)),
            What::Text { at, .. } | What::Number(at, _) => shift(at, by),
            What::Zoom { from, to } => {
                shift(from, by);
                shift(to, by);
            }
        }
    }

    /// The picture below it lies in another way, and `to` is where each place is now. What is hidden
    /// stays so: what hides it gets larger where it has to.
    pub fn carry(&mut self, to: impl Fn(At) -> At) {
        match &mut self.what {
            What::Arrow(area) | What::Line(area) => *area = area.map(to),
            What::Pen { way, .. } => way.iter_mut().for_each(|at| *at = to(*at)),
            What::Number(at, _) => *at = to(*at),
            What::Zoom { from, to: lens } => (*from, *lens) = (to(*from), to(*lens)),
            What::Blur(area) => *area = around(*area, to),
            What::Box(area) | What::Oval(area) | What::Spot(area) => {
                // one that leans is a box as before
                let [a, b] = ordered(*area);
                let was = middle([a, b]);
                let (now, half) = (to(was), [(b[0] - a[0]) / 2.0, (b[1] - a[1]) / 2.0]);
                let right = to([was[0] + 1.0, was[1]]);
                let is_upright = (right[0] - now[0]).abs() >= (right[1] - now[1]).abs();
                let [x, y] = if is_upright { half } else { [half[1], half[0]] };
                *area = [[now[0] - x, now[1] - y], [now[0] + x, now[1] + y]];
            }
            What::Text { at, room, .. } => {
                let now = to([at[0] + room[0] / 2.0, at[1] + room[1] / 2.0]);
                *at = [now[0] - room[0] / 2.0, now[1] - room[1] / 2.0];
            }
        }
    }

    /// So many times as large around a place: its lines and letters too.
    pub fn grow(&mut self, around: At, by: f32) {
        let to = |at: At| [0, 1].map(|side| around[side] + (at[side] - around[side]) * by);
        let before = self.wide;
        let wide = match &mut self.what {
            What::Arrow(area)
            | What::Line(area)
            | What::Box(area)
            | What::Oval(area)
            | What::Blur(area)
            | What::Spot(area) => {
                *area = area.map(to);
                before * by
            }
            What::Pen { way, .. } => {
                way.iter_mut().for_each(|at| *at = to(*at));
                before * by
            }
            What::Number(at, _) => {
                *at = to(*at);
                beside_letters(letters(before) * by)
            }
            What::Zoom { from, to: there } => {
                (*from, *there) = (to(*from), to(*there));
                beside_lens(lens(before) * by)
            }
            What::Text { at, room, .. } => {
                let wide = beside_letters(letters(before) * by);
                let middle = to([at[0] + room[0] / 2.0, at[1] + room[1] / 2.0]);
                *room = room.map(|side| side * letters(wide) / letters(before));
                *at = [middle[0] - room[0] / 2.0, middle[1] - room[1] / 2.0];
                wide
            }
        };
        self.wide = wide.clamp(0.05, 1e4);
    }

    /// Whether it is so small that nobody meant to draw it.
    pub fn is_slip(&self, least: f32) -> bool {
        let [a, b] = self.area();
        let [w, h] = [b[0] - a[0], b[1] - a[1]];
        match &self.what {
            What::Arrow(_) | What::Line(_) => w.hypot(h) < least * 2.0,
            What::Box(_) | What::Oval(_) | What::Blur(_) | What::Spot(_) => w.min(h) < least,
            What::Pen { way, .. } => way.len() < 2,
            What::Text { says, .. } => says.trim().is_empty(),
            // a click is enough for these
            What::Number(..) | What::Zoom { .. } => false,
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
        Mark { what, color: [255, 0, 0], wide: 4.0, is_other: false }
    }

    fn other(what: What) -> Mark {
        Mark { is_other: true, ..mark(what) }
    }

    const AREA: Area = [[10.0, 10.0], [50.0, 30.0]];

    #[test]
    fn a_mark_is_taken_by_its_lines_and_its_ends() {
        let arrow = mark(What::Arrow([[10.0, 10.0], [110.0, 10.0]]));
        assert_eq!(arrow.grip([60.0, 15.0], 4.0), Some(Grip::Whole));
        assert_eq!(arrow.grip([60.0, 30.0], 4.0), None);
        assert_eq!(arrow.grip([108.0, 12.0], 4.0), Some(Grip::Place(1)));
        let outline = mark(What::Box(AREA));
        assert_eq!(outline.grip([30.0, 20.0], 3.0), None, "inside one can draw");
        assert_eq!(outline.grip([30.0, 11.0], 3.0), Some(Grip::Whole));
        assert_eq!(outline.grip([50.0, 11.0], 3.0), Some(Grip::Place(1)));
        assert_eq!(other(What::Box(AREA)).grip([30.0, 20.0], 3.0), Some(Grip::Whole));
        assert_eq!(mark(What::Blur(AREA)).grip([30.0, 20.0], 3.0), None);
        assert_eq!(mark(What::Oval(AREA)).grip([30.0, 10.0], 3.0), Some(Grip::Whole));
        assert_eq!(other(What::Oval(AREA)).grip([30.0, 20.0], 3.0), Some(Grip::Whole));
        assert_eq!(mark(What::Number([30.0, 30.0], 1)).grip([40.0, 35.0], 3.0), Some(Grip::Whole));
        let lens = mark(What::Zoom { from: [300.0, 20.0], to: [30.0, 20.0] });
        assert_eq!(lens.grip([60.0, 50.0], 3.0), Some(Grip::Place(1)));
        assert_eq!(lens.grip([301.0, 20.0], 3.0), Some(Grip::Place(0)));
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
    fn a_text_gets_larger_and_smaller_by_its_corners_and_the_one_across_stays() {
        let text = mark(What::Text {
            at: [100.0, 50.0],
            says: "ab".into(),
            room: [64.0, 32.0],
            script: Script::default(),
        });
        let close = |a: At, b: At| far(a, b) < 0.01;
        for (nth, corner) in text.places().into_iter().enumerate() {
            assert_eq!(text.grip(corner, 4.0), Some(Grip::Place(nth)));
            let across = text.places()[(nth + 2) % 4];
            let to = [0, 1].map(|side| across[side] + (corner[side] - across[side]) * 2.0);
            let mut pulled = text.clone();
            pulled.pull(Grip::Place(nth), to, [0.0; 2]);
            assert!(close(pulled.places()[nth], to), "{nth}: {:?}", pulled.places());
            assert!(close(pulled.places()[(nth + 2) % 4], across), "{nth}");
            assert_eq!(letters(pulled.wide), letters(text.wide) * 2.0);
            // past the corner across it is as small as can be, and not turned round
            pulled.pull(
                Grip::Place(nth),
                [across[0] * 2.0 - to[0], across[1] * 2.0 - to[1]],
                [0.0; 2],
            );
            assert_eq!(pulled.wide, 0.0);
            assert!(close(pulled.places()[(nth + 2) % 4], across) && pulled.area()[1][0] > 0.0);
        }
        // its middle moves it, however small it is on the screen
        assert_eq!(text.grip([132.0, 66.0], 40.0), Some(Grip::Whole));
    }

    #[test]
    fn a_number_and_a_lens_have_a_size_to_pull_too() {
        let mut number = mark(What::Number([100.0, 100.0], 1));
        number.pull(Grip::Place(2), [168.0, 150.0], [0.0; 2]);
        assert!((disc(number.wide) - 68.0).abs() < 0.01);
        assert!(matches!(number.what, What::Number([100.0, 100.0], 1)));

        let mut zoom = mark(What::Zoom { from: [20.0, 20.0], to: [300.0, 300.0] });
        let rim = zoom.places()[2];
        assert_eq!(zoom.grip(rim, 4.0), Some(Grip::Place(2)));
        zoom.pull(Grip::Place(2), [300.0, 420.0], [0.0; 2]);
        assert!((lens(zoom.wide) - 120.0).abs() < 0.01);
        assert!(matches!(zoom.what, What::Zoom { to: [300.0, 300.0], .. }));
    }

    #[test]
    fn what_nobody_meant_to_draw_is_known() {
        assert!(mark(What::Arrow([[0.0, 0.0], [3.0, 3.0]])).is_slip(4.0));
        assert!(!mark(What::Arrow([[0.0, 0.0], [30.0, 0.0]])).is_slip(4.0));
        assert!(mark(What::Blur([[0.0, 0.0], [30.0, 1.0]])).is_slip(4.0));
        let text = |says: &str| What::Text {
            at: [0.0; 2],
            says: says.into(),
            room: [0.0; 2],
            script: Script::default(),
        };
        assert!(mark(text("  ")).is_slip(4.0) && !mark(text("a")).is_slip(4.0));
        assert!(!mark(What::Number([0.0; 2], 3)).is_slip(4.0));
    }
}
