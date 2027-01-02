//! What nobody is to read: a piece of the picture of which a few colours are left. Pure.

use crate::base::Base;
use crate::draw::Sheet;
use crate::pixels::{Pixels, mean};
use crate::view::{Area, View, ordered, sides};

/// Of what is hidden so many pixels at least become one.
const COARSE: f32 = 14.0;

/// How many are left across and down of so many pixels: never so many that a letter could be told by
/// them.
fn many([w, h]: [f32; 2]) -> [usize; 2] {
    let coarse = COARSE.max(w.min(h) / 12.0);
    [w, h].map(|side| (side / coarse).ceil().max(1.0) as usize)
}

/// What is left of it, far apart.
pub struct Veil {
    area: Area,
    left: Pixels,
}

impl Veil {
    /// `None` where there is nothing of the picture.
    pub fn of(base: &Base, area: Area) -> Option<Self> {
        let all = base.area()[1];
        let area =
            ordered(area).map(|at| [0, 1].map(|side| at[side].round().clamp(0.0, all[side])));
        let [w, h] = sides(area);
        if w < 1.0 || h < 1.0 {
            return None;
        }
        let [across, down] = many([w, h]);
        let (from, wide) = base.whole();
        let ends = [from.w, from.h];
        // the pixels of one of them along a side
        let range = |nth: usize, many: usize, side: usize| {
            let at = |nth: usize| {
                let place = area[0][side] + (nth as f32 * sides(area)[side] / many as f32).floor();
                (place / wide) as usize
            };
            let first = at(nth).min(ends[side] - 1);
            first..at(nth + 1).clamp(first + 1, ends[side])
        };
        let mut of = Vec::with_capacity(across * down);
        for row in 0..down {
            let y = range(row, down, 1);
            for column in 0..across {
                let x = range(column, across, 0);
                let line = |y: usize| from.of[y * from.w..][x.clone()].iter();
                of.push(mean(y.clone().flat_map(line).map(|&pixel| (pixel, 1.0))));
            }
        }
        Some(Self { area, left: Pixels { w: across, h: down, of } })
    }

    /// Of all that is in a picture which lies at `area`.
    pub fn of_all(from: &Pixels, area: Area) -> Self {
        let [across, down] = many(sides(area));
        let range = |nth: usize, many: usize, end: usize| {
            let first = (nth * end / many).min(end - 1);
            first..((nth + 1) * end / many).clamp(first + 1, end)
        };
        let mut of = Vec::with_capacity(across * down);
        for row in 0..down {
            for column in 0..across {
                let x = range(column, across, from.w);
                let line = |y: usize| from.of[y * from.w..][x.clone()].iter();
                let y = range(row, down, from.h);
                of.push(mean(y.flat_map(line).map(|&pixel| (pixel, 1.0))));
            }
        }
        Self { area, left: Pixels { w: across, h: down, of } }
    }

    /// Covers what it is made of, in one piece or in squares.
    pub fn lay(&self, sheet: &mut Sheet<'_>, view: View, in_squares: bool) {
        let corners = self.area.map(|at| view.shown(at));
        let end = [sheet.w as f32, sheet.h as f32];
        let [x, y] = [0, 1].map(|side| {
            [corners[0][side], corners[1][side]].map(|v| v.round().clamp(0.0, end[side]) as usize)
        });
        let long = sides(corners);
        let many = [self.left.w as f32, self.left.h as f32];
        let place = |pixel: usize, side: usize| {
            let at = (pixel as f32 + 0.5 - corners[0][side]) / long[side] * many[side];
            at.clamp(0.0, many[side] - 0.01)
        };
        for row in y[0]..y[1] {
            let down = place(row, 1);
            for column in x[0]..x[1] {
                let across = place(column, 0);
                sheet.of[row * sheet.w + column] = match in_squares {
                    true => self.left.nearest(across, down),
                    false => self.left.between(across, down),
                };
            }
        }
    }
}
