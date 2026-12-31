//! Cuts a picture to a size, in this program: for a small one a program of its own takes far
//! longer to start than to do it.

use qxtui::Size;

/// One pixel or row of the result: where in the source it begins, and how much of each from there.
struct Mix {
    first: usize,
    parts: Vec<f32>,
}

/// How much a pixel counts that lies `far` pixels away: the curve ffmpeg cuts by, so that a
/// picture is as sharp whichever of the two made it.
fn weight(far: f64) -> f64 {
    match far {
        ..1.0 => (1.4 * far - 2.4) * far * far + 1.0,
        ..2.0 => ((3.0 - 0.6 * far) * far - 4.8) * far + 2.4,
        _ => 0.0,
    }
}

/// How `to` pixels are made of the middle `part` of `whole`.
fn mixes(whole: usize, part: f64, to: usize) -> Vec<Mix> {
    let step = part / to as f64;
    let start = (whole as f64 - part) / 2.0;
    // the nearest few where the picture grows, all beneath where it shrinks
    let wide = step.max(1.0);
    (0..to)
        .map(|n| {
            let middle = start + (n as f64 + 0.5) * step;
            let first = (middle - 2.0 * wide).floor().max(0.0) as usize;
            let end = ((middle + 2.0 * wide).ceil() as usize).min(whole);
            let near = |at: usize| weight((at as f64 + 0.5 - middle).abs() / wide);
            let sum: f64 = (first..end).map(near).sum();
            Mix { first, parts: (first..end).map(|at| (near(at) / sum) as f32).collect() }
        })
        .collect()
}

/// The middle of `rgba`, a picture of `size`, filling `to`. Both are four bytes a pixel, and
/// neither is empty.
pub fn middle(rgba: &[u8], size: Size, to: Size) -> Vec<u8> {
    let (w, h, wide, high) = (size.w as usize, size.h as usize, to.w as usize, to.h as usize);
    let scale = (w as f64 / wide as f64).min(h as f64 / high as f64);
    let across = mixes(w, wide as f64 * scale, wide);
    let down = mixes(h, high as f64 * scale, high);

    // colours count by how much they cover, so that a clear pixel's own doesn't shine through
    let top = down.first().map_or(0, |mix| mix.first);
    let end = down.last().map_or(0, |mix| mix.first + mix.parts.len());
    let mut rows = Vec::with_capacity((end - top) * wide);
    for row in rgba.chunks_exact(w * 4).take(end).skip(top) {
        let row = row.as_chunks::<4>().0;
        rows.extend(across.iter().map(|mix| {
            let mut sum = [0.0f32; 4];
            for (pixel, part) in row[mix.first..].iter().zip(&mix.parts) {
                let [r, g, b, alpha] = pixel.map(f32::from);
                let cover = alpha * part;
                sum[0] += r * cover;
                sum[1] += g * cover;
                sum[2] += b * cover;
                sum[3] += cover;
            }
            sum
        }));
    }

    let mut out = Vec::with_capacity(wide * high * 4);
    for mix in &down {
        for x in 0..wide {
            let mut sum = [0.0f32; 4];
            for (n, part) in mix.parts.iter().enumerate() {
                let from = &rows[(mix.first - top + n) * wide + x];
                for (all, one) in sum.iter_mut().zip(from) {
                    *all += one * part;
                }
            }
            let [r, g, b, alpha] = sum;
            let colour = |sum: f32| if alpha > 0.0 { (sum / alpha).round() as u8 } else { 0 };
            out.extend([colour(r), colour(g), colour(b), alpha.round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(size: Size, pixel: impl Fn(i32, i32) -> [u8; 4]) -> Vec<u8> {
        (0..size.h)
            .flat_map(|y| (0..size.w).map(move |x| (x, y)))
            .flat_map(|(x, y)| pixel(x, y))
            .collect()
    }

    #[test]
    fn one_colour_stays_it_at_every_size() {
        let colour = [200, 100, 7, 255];
        for (w, h) in [(1, 1), (256, 171), (171, 256), (256, 3), (2, 256)] {
            let size = Size::new(w, h);
            let from = picture(size, |_, _| colour);
            for to in [Size::new(1, 1), Size::new(79, 59), Size::new(300, 9)] {
                let made = middle(&from, size, to);
                assert_eq!(made.len(), (to.w * to.h * 4) as usize);
                assert!(made.chunks(4).all(|pixel| pixel == colour), "{size:?} to {to:?}");
            }
        }
    }

    #[test]
    fn the_middle_is_kept_and_what_is_too_much_is_cut_evenly() {
        // three equal stripes: only the middle one fits
        for lying in [true, false] {
            let size = if lying { Size::new(90, 30) } else { Size::new(30, 90) };
            let from = picture(size, |x, y| {
                [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]]
                    [(if lying { x } else { y } / 30) as usize]
            });
            let made = middle(&from, size, Size::new(10, 10));
            let middle = made.chunks(4).skip(11).take(8);
            assert!(middle.eq(std::iter::repeat_n([0, 255, 0, 255], 8)), "{lying}");
        }
    }

    #[test]
    fn neighbours_are_mixed_by_their_share() {
        // black and white by turns is grey where two make one, and an even rise stays even
        let size = Size::new(64, 64);
        let stripes = picture(size, |x, _| [(x % 2 * 255) as u8, 0, 0, 255]);
        for pixel in middle(&stripes, size, Size::new(16, 16)).chunks(4) {
            assert!(pixel[0].abs_diff(128) <= 16, "{pixel:?}");
        }
        let rise = picture(size, |x, _| [(x * 4) as u8, 0, 0, 255]);
        let made = middle(&rise, size, Size::new(8, 8));
        for x in 1..7 {
            assert!(made[x * 4].abs_diff((x * 32 + 14) as u8) <= 1, "{x}: {}", made[x * 4]);
        }
    }

    #[test]
    fn what_is_clear_gives_no_colour() {
        let size = Size::new(2, 1);
        let from = [255, 0, 0, 255, 0, 255, 0, 0];
        assert_eq!(middle(&from, size, Size::new(1, 1))[..3], [255, 0, 0]);
        let clear = middle(&[9, 9, 9, 0], Size::new(1, 1), Size::new(3, 3));
        assert!(clear.iter().all(|&byte| byte == 0));
    }
}
