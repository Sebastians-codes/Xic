//! Shapes laid into pixels, with soft edges. Pure. A shape is told by how far a pixel is from it:
//! its ink is where that is below nothing, and a faint shadow around it sets it off from whatever it
//! is on.

use crate::pixels::{Rgb, over};
use crate::view::{Area, At, sides};

/// Pixels to draw into, rows from the top.
pub struct Sheet<'a> {
    pub w: usize,
    pub h: usize,
    pub of: &'a mut [u32],
}

/// How a shape is laid down.
#[derive(Clone, Copy, Debug)]
pub struct Ink {
    pub color: Rgb,
    /// How much of what is below it covers, 0 to 1.
    pub cover: f32,
    /// How far its shadow reaches, in pixels; 0 for none.
    pub shadow: f32,
}

impl Ink {
    pub fn plain(color: Rgb) -> Self {
        Self { color, cover: 1.0, shadow: 0.0 }
    }
}

const DARK: Rgb = [0, 0, 0];
/// How dark a shadow is right at its shape.
const SHADE: f32 = 0.34;

/// Distances from a shape, for the pixels around it.
struct Field {
    /// The first pixel, and how many there are.
    at: [usize; 2],
    w: usize,
    h: usize,
    of: Vec<f32>,
}

impl Sheet<'_> {
    /// The pixels that touch an area grown by `more`: the first, and the one after the last.
    fn touched(&self, [a, b]: Area, more: f32) -> Option<[[usize; 2]; 2]> {
        let ends = [self.w, self.h];
        let from = [0, 1].map(|side| (a[side] - more).floor().max(0.0) as usize);
        let to = [0, 1].map(|side| ((b[side] + more).ceil().max(0.0) as usize).min(ends[side]));
        (from[0] < to[0] && from[1] < to[1]).then_some([from, to])
    }

    fn field(&self, area: Area, more: f32) -> Option<Field> {
        let [from, to] = self.touched(area, more)?;
        let [w, h] = [to[0] - from[0], to[1] - from[1]];
        Some(Field { at: from, w, h, of: vec![f32::MAX; w * h] })
    }

    fn lay(&mut self, field: &Field, ink: Ink) {
        for (row, distances) in field.of.chunks_exact(field.w).enumerate() {
            let from = (field.at[1] + row) * self.w + field.at[0];
            for (pixel, &far) in self.of[from..][..field.w].iter_mut().zip(distances) {
                let inked = (0.5 - far).clamp(0.0, 1.0);
                if ink.shadow > 0.0 && inked < 1.0 && far < ink.shadow {
                    let near = 1.0 - (far / ink.shadow).clamp(0.0, 1.0);
                    over(pixel, DARK, SHADE * near * near * ink.cover);
                }
                over(pixel, ink.color, inked * ink.cover);
            }
        }
    }

    /// A shape by the distance each place is from it. `area` is where it is.
    pub fn shape(&mut self, area: Area, ink: Ink, far: impl Fn(At) -> f32) {
        let Some(mut field) = self.field(area, ink.shadow + 1.0) else { return };
        field.fill(far);
        self.lay(&field, ink);
    }

    /// The edge of a box, `wide` across, its corners `round`; or all of it.
    pub fn frame(&mut self, area: Area, (wide, round): (f32, f32), is_full: bool, ink: Ink) {
        let half = wide / 2.0;
        let grown = [area[0].map(|v| v - half), area[1].map(|v| v + half)];
        self.shape(grown, ink, |at| {
            let edge = from_box(at, area, round);
            if is_full { edge - half } else { edge.abs() - half }
        });
    }

    /// One line through all of `way`, round where it turns and ends. Where it crosses itself it is
    /// no darker.
    pub fn line(&mut self, way: &[At], wide: f32, ink: Ink) {
        let half = wide / 2.0;
        let Some(first) = way.first() else { return };
        let area = way.iter().fold([*first; 2], |[a, b], at| {
            [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
        });
        let more = half + ink.shadow + 1.0;
        let Some(mut field) = self.field(area, more) else { return };
        let whole = [way[0], way[0]];
        let pieces = way.windows(2).map(|two| [two[0], two[1]]);
        for piece in std::iter::once(whole).chain(pieces) {
            field.nearer(piece, more, |at| crate::marks::beside(at, piece) - half);
        }
        self.lay(&field, ink);
    }

    /// An arrow that grows from its tail to its head.
    pub fn arrow(&mut self, [tail, tip]: Area, wide: f32, ink: Ink) {
        let [x, y] = [tip[0] - tail[0], tip[1] - tail[1]];
        let long = x.hypot(y).max(0.01);
        let (ahead, aside) = ([x / long, y / long], [-y / long, x / long]);
        // the corners are round, by as much as they are drawn further in
        let round = wide * 0.22;
        let head = (wide * 4.6).min(long * 0.62);
        let barb = head * 0.5;
        let place = |along: f32, off: f32| {
            [0, 1].map(|side| tail[side] + ahead[side] * along + aside[side] * off)
        };
        let neck = long - head * 0.84;
        let corners = [
            place(round, wide * 0.16),
            place(neck, wide * 0.5 - round * 0.4),
            place(long - head, barb - round),
            place(long - round * 1.6, 0.0),
            place(long - head, round - barb),
            place(neck, round * 0.4 - wide * 0.5),
            place(round, wide * -0.16),
        ];
        let area = corners.iter().fold([tail; 2], |[a, b], at| {
            [[a[0].min(at[0]), a[1].min(at[1])], [b[0].max(at[0]), b[1].max(at[1])]]
        });
        let area = [area[0].map(|v| v - round), area[1].map(|v| v + round)];
        self.shape(area, ink, |at| from_corners(at, &corners) - round);
    }

    /// What is outside `area` lets so much through that only `seen` of it is left, 0 to 1.
    pub fn fade_around(&mut self, area: Area, seen: f32) {
        let seen = (seen.clamp(0.0, 1.0) * 256.0) as u32;
        let inside = [0, 1].map(|side| {
            let end = [self.w, self.h][side] as f32;
            [area[0][side], area[1][side]].map(|v| v.round().clamp(0.0, end) as usize)
        });
        let faint = |pixels: &mut [u32]| {
            for pixel in pixels {
                let alpha = ((*pixel >> 24) * seen) >> 8;
                *pixel = *pixel & 0x00ff_ffff | alpha << 24;
            }
        };
        for (y, row) in self.of.chunks_exact_mut(self.w).enumerate() {
            if (inside[1][0]..inside[1][1]).contains(&y) {
                faint(&mut row[..inside[0][0]]);
                faint(&mut row[inside[0][1]..]);
            } else {
                faint(row);
            }
        }
    }
}

impl Field {
    fn fill(&mut self, far: impl Fn(At) -> f32) {
        for (nth, distance) in self.of.iter_mut().enumerate() {
            let pixel = [self.at[0] + nth % self.w, self.at[1] + nth / self.w];
            *distance = far(pixel.map(|v| v as f32 + 0.5));
        }
    }

    /// Takes in one more piece of a shape, which has a say only as far as `more` around it.
    fn nearer(&mut self, [a, b]: Area, more: f32, far: impl Fn(At) -> f32) {
        let ends = [self.w, self.h];
        let [x, y] = [0, 1].map(|side| {
            let first = self.at[side] as f32;
            let from = (a[side].min(b[side]) - more - first).floor().max(0.0) as usize;
            let to = (a[side].max(b[side]) + more - first).ceil().max(0.0) as usize;
            from.min(ends[side])..to.min(ends[side])
        });
        for row in y {
            for column in x.clone() {
                let at = [self.at[0] + column, self.at[1] + row].map(|v| v as f32 + 0.5);
                let distance = &mut self.of[row * self.w + column];
                *distance = distance.min(far(at));
            }
        }
    }
}

/// How far a place is from the edge of a box, less than nothing inside.
fn from_box(at: At, area: Area, round: f32) -> f32 {
    let half = sides(area).map(|side| side / 2.0);
    let round = round.min(half[0]).min(half[1]).max(0.0);
    let off = [0, 1].map(|side| (at[side] - area[0][side] - half[side]).abs() - half[side] + round);
    off[0].max(0.0).hypot(off[1].max(0.0)) + off[0].max(off[1]).min(0.0) - round
}

/// How far a place is from the edge of a shape with these corners, less than nothing inside.
fn from_corners(at: At, corners: &[At]) -> f32 {
    let (mut nearest, mut is_inside) = (f32::MAX, false);
    for (nth, &a) in corners.iter().enumerate() {
        let b = corners[(nth + 1) % corners.len()];
        nearest = nearest.min(crate::marks::beside(at, [a, b]));
        if (a[1] > at[1]) != (b[1] > at[1])
            && at[0] < (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            is_inside = !is_inside;
        }
    }
    if is_inside { -nearest } else { nearest }
}

/// A way drawn by hand without its corners: it goes from the middle of each piece to that of the
/// next.
pub fn smooth(way: &[At]) -> Vec<At> {
    let [first, .., last] = way else { return way.to_vec() };
    let middle = |a: At, b: At| [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let mut out = vec![*first];
    for three in way.windows(3) {
        let (from, to) = (middle(three[0], three[1]), middle(three[1], three[2]));
        let long = (to[0] - from[0]).hypot(to[1] - from[1]);
        let steps = (long / 3.0).ceil().clamp(1.0, 24.0) as usize;
        for step in 0..=steps {
            let part = step as f32 / steps as f32;
            let [before, after] = [(from, three[1]), (three[1], to)]
                .map(|(a, b)| [0, 1].map(|side| a[side] + (b[side] - a[side]) * part));
            out.push([0, 1].map(|side| before[side] + (after[side] - before[side]) * part));
        }
    }
    out.push(*last);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    const WHITE: u32 = u32::MAX;
    const RED: Rgb = [255, 0, 0];

    fn drawn(w: usize, h: usize, draw: impl FnOnce(&mut Sheet<'_>)) -> Vec<u32> {
        let mut of = vec![WHITE; w * h];
        draw(&mut Sheet { w, h, of: &mut of });
        of
    }

    #[test]
    fn a_line_has_its_width_and_soft_ends() {
        let of = drawn(20, 9, |sheet| {
            sheet.line(&[[5.0, 4.5], [15.0, 4.5]], 3.0, Ink::plain(RED));
        });
        let column = |x: usize| (0..9).filter(|y| of[y * 20 + x] == word(RED, 255)).count();
        assert_eq!(column(10), 3);
        assert_eq!(column(1), 0);
        assert_eq!(of[0], WHITE);
    }

    #[test]
    fn one_that_lets_through_is_no_darker_where_it_crosses_itself() {
        let ink = Ink { cover: 0.5, ..Ink::plain(RED) };
        let way = [[2.0, 10.5], [18.0, 10.5], [10.5, 2.0], [10.5, 18.0]];
        let of = drawn(20, 20, |sheet| sheet.line(&way, 3.0, ink));
        assert_eq!(of[10 * 20 + 10], of[10 * 20 + 5]);
        assert_ne!(of[10 * 20 + 10], WHITE);
    }

    #[test]
    fn a_frame_leaves_what_is_in_it() {
        let area = [[4.0, 4.0], [16.0, 16.0]];
        let of = drawn(20, 20, |sheet| sheet.frame(area, (2.0, 2.0), false, Ink::plain(RED)));
        assert_eq!((of[10 * 20 + 10], of[10 * 20 + 4]), (WHITE, word(RED, 255)));
        let of = drawn(20, 20, |sheet| sheet.frame(area, (2.0, 2.0), true, Ink::plain(RED)));
        assert_eq!(of[10 * 20 + 10], word(RED, 255));
    }

    #[test]
    fn an_arrow_is_widest_at_its_head() {
        let of = drawn(100, 40, |sheet| {
            sheet.arrow([[5.0, 20.0], [95.0, 20.0]], 6.0, Ink::plain(RED));
        });
        let column = |x: usize| (0..40).filter(|y| of[y * 100 + x] != WHITE).count();
        assert!(
            column(10) < column(60) && column(60) < column(70),
            "{:?}",
            [10, 60, 70].map(column)
        );
        assert!(column(96) == 0 && column(92) > 0);
        // and one that has just begun is drawn too
        drawn(9, 9, |sheet| sheet.arrow([[4.0, 4.0], [4.0, 4.0]], 6.0, Ink::plain(RED)));
    }

    #[test]
    fn what_is_outside_goes_faint() {
        let of = drawn(4, 1, |sheet| sheet.fade_around([[1.0, 0.0], [3.0, 1.0]], 0.5));
        assert_eq!(of.map(|pixel| pixel >> 24), [127, 255, 255, 127]);
    }

    trait Map<const N: usize> {
        fn map(&self, of: impl Fn(u32) -> u32) -> [u32; N];
    }

    impl<const N: usize> Map<N> for Vec<u32> {
        fn map(&self, of: impl Fn(u32) -> u32) -> [u32; N] {
            std::array::from_fn(|nth| of(self[nth]))
        }
    }

    #[test]
    fn a_way_loses_its_corners_and_keeps_its_ends() {
        let way = smooth(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
        assert_eq!((way[0], *way.last().unwrap()), ([0.0, 0.0], [10.0, 10.0]));
        assert!(way.iter().all(|at| *at != [10.0, 0.0]) && way.len() > 4);
    }
}
