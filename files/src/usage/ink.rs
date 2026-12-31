//! Smooth strokes and large figures, as pixels.

/// Lays `colour` over one pixel of RGBA, `solid` from 0 to 1 of it.
pub(super) fn over(pixel: &mut [u8], colour: [u8; 3], solid: f64) {
    let below = f64::from(pixel[3]) / 255.0 * (1.0 - solid);
    let all = solid + below;
    if all <= 0.0 {
        return;
    }
    for (to, from) in pixel.iter_mut().zip(colour) {
        *to = ((f64::from(from) * solid + f64::from(*to) * below) / all).round() as u8;
    }
    pixel[3] = (all * 255.0).round() as u8;
}

/// A line of round ends from `a` to `b`, `thick` pixels wide.
pub(super) fn stroke(
    pixels: &mut [u8],
    width: i32,
    (a, b): ((f64, f64), (f64, f64)),
    thick: f64,
    colour: [u8; 3],
) {
    let height = pixels.len() as i32 / 4 / width.max(1);
    let reach = thick / 2.0 + 1.0;
    let range = |from: f64, to: f64, end: i32| {
        let first = (from.min(to) - reach).floor().max(0.0) as i32;
        first..((from.max(to) + reach).ceil() as i32).min(end)
    };
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = (dx * dx + dy * dy).max(f64::EPSILON);
    for y in range(a.1, b.1, height) {
        for x in range(a.0, b.0, width) {
            let (px, py) = (f64::from(x) + 0.5 - a.0, f64::from(y) + 0.5 - a.1);
            let along = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
            let away = (px - along * dx).hypot(py - along * dy);
            let solid = (thick / 2.0 - away + 0.5).clamp(0.0, 1.0);
            if solid > 0.0 {
                let at = (y * width + x) as usize * 4;
                // strokes that meet don't add up
                if f64::from(pixels[at + 3]) < solid * 255.0 {
                    pixels[at..at + 3].copy_from_slice(&colour);
                    pixels[at + 3] = (solid * 255.0).round() as u8;
                }
            }
        }
    }
}

/// The strokes of a sign on a grid four wide and eight high, and how wide it is.
fn glyph(sign: char) -> (i32, &'static [&'static [(u8, u8)]]) {
    match sign {
        '0' => (4, &[&[(1, 0), (3, 0), (4, 1), (4, 7), (3, 8), (1, 8), (0, 7), (0, 1), (1, 0)]]),
        '1' => (3, &[&[(0, 2), (2, 0), (2, 8)]]),
        '2' => (4, &[&[(0, 1), (1, 0), (3, 0), (4, 1), (4, 3), (0, 8), (4, 8)]]),
        '3' => (
            4,
            &[
                &[(0, 0), (3, 0), (4, 1), (4, 3), (3, 4), (1, 4)],
                &[(3, 4), (4, 5), (4, 7), (3, 8), (0, 8)],
            ],
        ),
        '4' => (4, &[&[(3, 8), (3, 0), (0, 5), (4, 5)]]),
        '5' => (4, &[&[(4, 0), (0, 0), (0, 3), (3, 3), (4, 4), (4, 7), (3, 8), (0, 8)]]),
        '6' => (
            4,
            &[&[(3, 0), (1, 0), (0, 2), (0, 7), (1, 8), (3, 8), (4, 7), (4, 5), (3, 4), (0, 4)]],
        ),
        '7' => (4, &[&[(0, 0), (4, 0), (1, 8)]]),
        '8' => (
            4,
            &[
                &[(1, 0), (3, 0), (4, 1), (4, 3), (3, 4), (1, 4), (0, 3), (0, 1), (1, 0)],
                &[(1, 4), (0, 5), (0, 7), (1, 8), (3, 8), (4, 7), (4, 5), (3, 4)],
            ],
        ),
        '9' => (
            4,
            &[&[(1, 8), (3, 8), (4, 6), (4, 1), (3, 0), (1, 0), (0, 1), (0, 3), (1, 4), (4, 4)]],
        ),
        '.' => (1, &[&[(0, 8), (0, 8)]]),
        'B' => (
            4,
            &[
                &[(0, 0), (0, 8), (3, 8), (4, 7), (4, 5), (3, 4), (0, 4)],
                &[(0, 0), (3, 0), (4, 1), (4, 3), (3, 4)],
            ],
        ),
        'k' => (4, &[&[(0, 0), (0, 8)], &[(4, 3), (0, 6)], &[(1, 5), (4, 8)]]),
        'M' => (5, &[&[(0, 8), (0, 0), (2, 4), (5, 0), (5, 8)]]),
        'G' => (
            4,
            &[&[(4, 1), (3, 0), (1, 0), (0, 1), (0, 7), (1, 8), (3, 8), (4, 7), (4, 4), (2, 4)]],
        ),
        'T' => (4, &[&[(0, 0), (4, 0)], &[(2, 0), (2, 8)]]),
        _ => (2, &[]),
    }
}

/// From the start of one sign to the ink's left and right end, in units of an eighth of
/// their height.
fn extent(line: &str) -> (f64, f64) {
    let (mut x, mut ends) = (0.0, (f64::MAX, f64::MIN));
    for sign in line.chars() {
        let (columns, strokes) = glyph(sign);
        for &(px, _) in strokes.iter().copied().flatten() {
            let at = x + f64::from(px);
            ends = (ends.0.min(at), ends.1.max(at));
        }
        x += f64::from(columns) + 2.2;
    }
    if ends.0 > ends.1 { (0.0, 0.0) } else { ends }
}

fn thickness(tall: f64) -> f64 {
    (tall / 9.0).max(1.5)
}

/// How wide the ink of `line` is in figures `tall` pixels high.
pub(super) fn width_of(line: &str, tall: f64) -> f64 {
    let (left, right) = extent(line);
    (right - left) * tall / 8.0 + thickness(tall)
}

/// `line` in figures `tall` pixels high on a picture of `width` by `height`, the middle of its
/// ink at `middle`.
pub(super) fn figures(
    line: &str,
    tall: f64,
    (width, height): (i32, i32),
    middle: (f64, f64),
    colour: [u8; 3],
) -> Vec<u8> {
    let mut pixels = vec![0; (width.max(0) * height.max(0)) as usize * 4];
    let unit = tall / 8.0;
    let thick = thickness(tall);
    let (left, right) = extent(line);
    let mut x = middle.0 - (left + right) / 2.0 * unit;
    let top = middle.1 - tall / 2.0;
    for sign in line.chars() {
        let (columns, strokes) = glyph(sign);
        let at = |(px, py): (u8, u8)| (x + f64::from(px) * unit, top + f64::from(py) * unit);
        for points in strokes {
            for pair in points.windows(2) {
                stroke(&mut pixels, width, (at(pair[0]), at(pair[1])), thick, colour);
            }
        }
        x += f64::from(columns) * unit + 2.2 * unit;
    }
    pixels
}
