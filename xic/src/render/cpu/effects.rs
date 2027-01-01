//! Drawing with rounded corners and opacity. Square and opaque elements take
//! none of the longer way round.

use layout::Rect;

use super::{Canvas, Pixels, blend, sides};
use crate::render::round;
use crate::render::scene::{Element, Shown, intersection};

/// How many pixels of a surface seen through are fetched at once.
const AT_ONCE: usize = 256;

/// Calls `run` with the pieces of `area`, which lies in `shape`, a row high
/// each, and how much of them the shape covers with its corners of `radius`.
fn runs(area: Rect, shape: Rect, radius: i32, mut run: impl FnMut(Rect, f32)) {
    for y in area.loc.y..area.bottom() {
        let corners = round::corners_in(shape, radius, y);
        let (from, to) = (area.loc.x, area.right());
        let middle = (shape.loc.x + corners).clamp(from, to);
        let end = (shape.right() - corners).clamp(middle, to);
        for x in (from..middle).chain(end..to) {
            run(Rect::new(x, y, 1, 1), round::coverage(shape, radius, x, y));
        }
        if end > middle {
            run(Rect::new(middle, y, end - middle, 1), 1.0);
        }
    }
}

impl Canvas<'_> {
    /// The part `area` of an element's rectangle in its colour.
    pub(super) fn filled(&mut self, element: &Element, area: Rect) {
        if element.corner_radius <= 0 {
            return self.fill(area, element.colour, element.opacity);
        }
        runs(
            area,
            element.shape(),
            element.corner_radius,
            |piece, covered| {
                self.fill(piece, element.colour, element.opacity * covered);
            },
        );
    }

    /// A border of `width` around rounded corners: what the shape covers and
    /// the one inside it does not.
    pub(super) fn ring(&mut self, element: &Element, width: i32, area: Rect) {
        self.bordered(element, width, area, |_, _| element.colour);
    }

    /// The same running from the element's colour to `end` along `angle`.
    pub(super) fn gradient(
        &mut self,
        element: &Element,
        width: i32,
        (middle, end, angle): (Option<u32>, u32, i32),
        area: Rect,
    ) {
        let (shape, along) = (element.shape(), round::direction(angle));
        self.bordered(element, width, area, |x, y| {
            let t = round::along(shape, along, x, y);
            let mix = |from, to, t: f32| blend(from, to, (t * 256.0).round() as u32);
            match middle {
                None => mix(element.colour, end, t),
                Some(middle) if t < 0.5 => mix(element.colour, middle, 2.0 * t),
                Some(middle) => mix(middle, end, 2.0 * t - 1.0),
            }
        });
    }

    fn bordered(
        &mut self,
        element: &Element,
        width: i32,
        area: Rect,
        colour: impl Fn(i32, i32) -> u32,
    ) {
        let shape = element.shape();
        let radius = round::radius(shape, element.corner_radius);
        let (inner, within) = round::inside(shape, radius, width);
        // Beyond these strips nothing of the border lies.
        let strips = sides(
            shape,
            width.max(radius).min(shape.size.w.min(shape.size.h) / 2),
        );
        for strip in strips {
            let piece = intersection(strip, area);
            for y in piece.loc.y..piece.bottom() {
                for x in piece.loc.x..piece.right() {
                    let pixel = Rect::new(x, y, 1, 1);
                    let hole = match intersection(pixel, inner).size.w {
                        0 => 0.0,
                        _ => round::coverage(inner, within, x, y),
                    };
                    let covered = (round::coverage(shape, radius, x, y) - hole).max(0.0);
                    self.fill(pixel, colour(x, y), element.opacity * covered);
                }
            }
        }
    }

    /// The part `area` of a shadow. Along a straight edge one value fills a
    /// whole run; only the corners are worked out pixel by pixel.
    pub(super) fn shadow(&mut self, element: &Element, cast: (i32, i32), area: Rect) {
        let (shape, radius) = (element.shape(), element.corner_radius);
        // Farther than this from two sides, the other two alone count.
        let near = round::radius(shape, radius) + cast.0 + cast.1.abs() + 1;
        let (left, top) = (shape.loc.x + near, shape.loc.y + near);
        let (right, bottom) = (shape.right() - near, shape.bottom() - near);
        for strip in round::around(element.bounds(), shape, radius) {
            let piece = intersection(strip, area);
            let mut y = piece.loc.y;
            while y < piece.bottom() {
                let mut x = piece.loc.x;
                let tall = run(y, (top, bottom), piece.bottom());
                while x < piece.right() {
                    let wide = run(x, (left, right), piece.right());
                    let dark = round::shade(shape, radius, cast, x, y);
                    let alike = Rect::new(x, y, wide, tall);
                    self.fill(alike, element.colour, element.opacity * dark);
                    x += wide;
                }
                y += tall;
            }
        }
    }

    /// The part `area` of a surface element, straight from the client's
    /// memory into the canvas where it is square and opaque.
    pub(super) fn surface(
        &mut self,
        element: &Element,
        shown: Shown,
        area: Rect,
        pixels: &mut impl Pixels,
    ) {
        if area.size.w <= 0 || area.size.h <= 0 {
            return;
        }
        if element.corner_radius <= 0 && element.opacity >= 1.0 {
            return self.copied(element.rect, &shown, area, pixels);
        }
        runs(
            area,
            element.shape(),
            element.corner_radius,
            |piece, covered| match element.opacity * covered {
                alpha if alpha >= 1.0 => self.copied(element.rect, &shown, piece, pixels),
                alpha if alpha > 0.0 => self.mixed(element.rect, &shown, piece, alpha, pixels),
                _ => {}
            },
        );
    }

    fn copied(&mut self, rect: Rect, shown: &Shown, area: Rect, pixels: &mut impl Pixels) {
        let stride = self.size.w as usize;
        let (x, w) = (area.loc.x as usize, area.size.w as usize);
        let size = (rect.size.w, rect.size.h);
        for y in area.loc.y..area.bottom() {
            let start = y as usize * stride + x;
            let Some(row) = self.pixels.get_mut(start..start + w) else {
                return;
            };
            let from = (area.loc.x - rect.loc.x, y - rect.loc.y);
            pixels.row(shown, size, from, row);
        }
    }

    /// One row of a surface, `alpha` of it over what is there: the surface is
    /// laid over a copy, which then goes in by that much.
    fn mixed(
        &mut self,
        rect: Rect,
        shown: &Shown,
        row: Rect,
        alpha: f32,
        pixels: &mut impl Pixels,
    ) {
        // As `fill` counts it.
        let alpha = (alpha * 256.0) as u32;
        let start = row.loc.y as usize * self.size.w as usize + row.loc.x as usize;
        let Some(under) = self.pixels.get_mut(start..start + row.size.w as usize) else {
            return;
        };
        let size = (rect.size.w, rect.size.h);
        let (mut x, y) = (row.loc.x - rect.loc.x, row.loc.y - rect.loc.y);
        for chunk in under.chunks_mut(AT_ONCE) {
            let mut over = [0; AT_ONCE];
            let over = &mut over[..chunk.len()];
            over.copy_from_slice(chunk);
            pixels.row(shown, size, (x, y), over);
            for (pixel, &laid) in chunk.iter_mut().zip(over.iter()) {
                *pixel = blend(*pixel, laid, alpha);
            }
            x += chunk.len() as i32;
        }
    }
}

/// How many pixels from `at` share a value: those of the `middle` stretch all
/// at once, up to `end`.
fn run(at: i32, (from, to): (i32, i32), end: i32) -> i32 {
    match at >= from && at < to {
        true => to.min(end) - at,
        false => 1,
    }
}

#[cfg(test)]
mod tests;
