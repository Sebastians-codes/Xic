//! The digits of a size, `0123456789×`, as strokes of our own drawn smooth at
//! any height: xic has no font, and needs no more than these. Pure.

use std::f32::consts::PI;

/// What the picture holds, in order.
pub const GLYPHS: usize = 11;
/// The place of the `×`.
pub const TIMES: usize = 10;

/// Against the height of a digit: how wide it is, the room around it, and how
/// thick its strokes are.
const WIDE: f32 = 0.56;
const MARGIN: f32 = 0.14;
const STROKE: f32 = 0.115;

/// White premultiplied glyphs beside one another, each in a cell of the same
/// size.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyphs {
    /// Of one cell.
    pub width: i32,
    pub height: i32,
    /// Rows of all [`GLYPHS`] cells.
    pub pixels: Vec<u32>,
}

type At = (f32, f32);

/// Points along an ellipse from one angle to another, in degrees with 0 to
/// the right and 90 downwards.
fn arc((x, y): At, (rx, ry): At, from: f32, to: f32) -> Vec<At> {
    const STEPS: u8 = 28;
    let step = |i: u8| (from + (to - from) * f32::from(i) / f32::from(STEPS)) * PI / 180.0;
    (0..=STEPS)
        .map(|i| (x + rx * step(i).cos(), y + ry * step(i).sin()))
        .collect()
}

/// The stem of a six, bending into its bowl.
fn stem() -> Vec<At> {
    let bend = |t: f32| {
        let (a, b, c) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
        (a * 0.43 + b * 0.04 + c * 0.02, b * 0.24 + c * 0.69)
    };
    (0..=16u8).map(|i| bend(f32::from(i) / 16.0)).collect()
}

/// The strokes of a glyph, in a box [`WIDE`] wide and 1 high.
fn strokes(glyph: usize) -> Vec<Vec<At>> {
    let ring = |at, radii| arc(at, radii, 0.0, 360.0);
    let six = || vec![ring((0.28, 0.69), (0.26, 0.31)), stem()];
    match glyph {
        0 => vec![ring((0.28, 0.5), (0.26, 0.5))],
        1 => vec![vec![(0.1, 0.2), (0.34, 0.0), (0.34, 1.0)]],
        2 => {
            let mut line = arc((0.28, 0.27), (0.25, 0.27), 190.0, 400.0);
            line.extend([(0.02, 1.0), (0.55, 1.0)]);
            vec![line]
        }
        3 => vec![
            arc((0.27, 0.25), (0.22, 0.25), 200.0, 450.0),
            arc((0.27, 0.74), (0.26, 0.26), 270.0, 520.0),
        ],
        4 => vec![vec![(0.42, 1.0), (0.42, 0.0), (0.0, 0.72), (0.56, 0.72)]],
        5 => {
            let mut line = vec![(0.5, 0.0), (0.1, 0.0), (0.06, 0.47)];
            line.extend(arc((0.27, 0.68), (0.26, 0.32), 220.0, 510.0));
            vec![line]
        }
        6 => six(),
        7 => vec![vec![(0.02, 0.0), (0.54, 0.0), (0.2, 1.0)]],
        8 => vec![
            ring((0.28, 0.24), (0.21, 0.24)),
            ring((0.28, 0.74), (0.26, 0.26)),
        ],
        // A six on its head.
        9 => {
            let turned = |(x, y): At| (WIDE - x, 1.0 - y);
            let turn = |line: Vec<At>| line.into_iter().map(turned).collect();
            six().into_iter().map(turn).collect()
        }
        _ => vec![
            vec![(0.1, 0.42), (0.46, 0.82)],
            vec![(0.46, 0.42), (0.1, 0.82)],
        ],
    }
}

/// How far `p` is from the line from `a` to `b`.
fn distance(p: At, a: At, b: At) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let along = match length > 0.0 {
        true => (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0),
        false => 0.0,
    };
    (p.0 - a.0 - along * dx).hypot(p.1 - a.1 - along * dy)
}

/// The glyphs with digits `digit` pixels high.
pub fn glyphs(digit: i32) -> Glyphs {
    let high = digit.clamp(4, 200) as f32;
    let width = ((WIDE + MARGIN * 2.0) * high).ceil() as i32;
    let height = ((1.0 + MARGIN * 2.0) * high).ceil() as i32;
    let row = width as usize * GLYPHS;
    let mut pixels = vec![0; row * height as usize];
    for glyph in 0..GLYPHS {
        let strokes = strokes(glyph);
        let segments = || strokes.iter().flat_map(|s| s.windows(2));
        for y in 0..height as usize {
            for x in 0..width as usize {
                let place = |v: usize| (v as f32 + 0.5) / high - MARGIN;
                let p = (place(x), place(y));
                let near = segments().map(|s| distance(p, s[0], s[1]));
                let near = near.fold(f32::MAX, f32::min);
                // A pixel wide at the edge, half of it on either side.
                let cover = ((STROKE / 2.0 - near) * high + 0.5).clamp(0.0, 1.0);
                let level = (cover * 255.0).round() as u32;
                pixels[y * row + glyph * width as usize + x] = level * 0x0101_0101;
            }
        }
    }
    Glyphs {
        width,
        height,
        pixels,
    }
}

/// The places in the picture of what writes `size`, as `640×480`.
pub fn spell(size: (i32, i32), mut each: impl FnMut(usize)) {
    number(size.0, &mut each);
    each(TIMES);
    number(size.1, &mut each);
}

fn number(value: i32, each: &mut impl FnMut(usize)) {
    let value = value.max(0);
    let mut place = 1;
    while value / place >= 10 {
        place *= 10;
    }
    while place > 0 {
        each((value / place % 10) as usize);
        place /= 10;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_spelt_digit_by_digit() {
        let mut out = Vec::new();
        spell((1920, 7), |g| out.push(g));
        assert_eq!(out, [1, 9, 2, 0, TIMES, 7]);
        out.clear();
        spell((0, 100), |g| out.push(g));
        assert_eq!(out, [0, TIMES, 1, 0, 0]);
    }

    /// How much of each cell is ink.
    fn ink(glyphs: &Glyphs, glyph: usize) -> Vec<u32> {
        let width = glyphs.width as usize;
        let rows = glyphs.pixels.chunks(width * GLYPHS);
        rows.flat_map(|row| &row[glyph * width..][..width])
            .map(|p| p >> 24)
            .collect()
    }

    #[test]
    fn every_glyph_is_another_and_stays_in_its_cell() {
        let drawn = glyphs(14);
        let cells: Vec<_> = (0..GLYPHS).map(|g| ink(&drawn, g)).collect();
        for (at, cell) in cells.iter().enumerate() {
            assert!(cell.contains(&255), "{at} has no full stroke");
            assert!(!cells[..at].contains(cell), "{at} looks like another");
            let width = drawn.width as usize;
            let sides = cell.chunks(width).any(|r| r[0] > 0 || r[width - 1] > 0);
            assert!(!sides, "{at} touches its neighbours");
        }
    }
}
