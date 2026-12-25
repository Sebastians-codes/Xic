//! A picture so small that nothing is told on it but its light, spread over a
//! large place behind other things: it goes to nothing at that place's ends.

use super::fb::{Buf, Rect};

/// How the last of a colour's steps is shared out among neighbours: a dark
/// glow has few of them, and would else be seen in bands.
const SHARE: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// Lays `px` (`sw` by `sh`) over `r`, so much of it at most (0 to 1), coming up
/// from its sides over `soft`, across and down.
pub fn fill_glow(b: &mut Buf, r: Rect, px: &[u32], (sw, sh): (u32, u32), most: f32, soft: (f32, f32)) {
    if r.w == 0 || r.h == 0 || sw == 0 || sh == 0 || px.len() < (sw * sh) as usize {
        return;
    }
    // Where each column and row is between two of the picture's, and how much
    // of it shows there.
    let taps = |n: u32, of: u32, soft: f32| -> Vec<(usize, usize, f32, f32)> {
        let one = |i: u32| {
            let at = ((i as f32 + 0.5) * of as f32 / n as f32 - 0.5).clamp(0.0, (of - 1) as f32);
            let in_by = (i as f32 + 0.5).min(n as f32 - i as f32 - 0.5) / soft.max(1.0);
            let t = in_by.clamp(0.0, 1.0);
            (at as usize, (at as usize + 1).min(of as usize - 1), at.fract(), t * t * (3.0 - 2.0 * t))
        };
        (0..n).map(one).collect()
    };
    let (x0, x1) = (r.x.max(b.x0), r.right().min(b.w));
    let (y0, y1) = (r.y.max(b.y0), r.bottom().min(b.h));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    // Drawn anew for every picture of a glide: what is the same all down a
    // column is worked out once, and the rest is so plain that the compiler
    // does several pixels at a time.
    let cols = &taps(r.w, sw, soft.0)[(x0 - r.x) as usize..(x1 - r.x) as usize];
    let n = cols.len();
    let across: Vec<f32> = cols.iter().map(|c| c.3 * most.clamp(0.0, 1.0)).collect();
    let part = |c: u32, k: usize| (c >> (16 - 8 * k) & 0xFF) as f32;
    let stretched = |row: usize| -> [Vec<f32>; 3] {
        let row = &px[row * sw as usize..(row + 1) * sw as usize];
        std::array::from_fn(|k| cols.iter().map(|&(l, m, w, _)| part(row[l], k) * (1.0 - w) + part(row[m], k) * w).collect())
    };
    let wide: Vec<[Vec<f32>; 3]> = (0..sh as usize).map(stretched).collect();
    let shares = SHARE.map(|s| -> Vec<f32> { (x0..x1).map(|x| (s[(x & 3) as usize] as f32 + 0.5) / 16.0 - 0.5).collect() });
    // The nearest whole number is in the lowest bits of a sum so large.
    let whole = |v: f32| (v + 12_582_912.0).to_bits() & 0xFF;
    let rows = taps(r.h, sh, soft.1);
    for y in y0..y1 {
        let (above, below, w, down) = rows[(y - r.y) as usize];
        let first = b.row(y) + x0 as usize;
        let line = &mut b.px[first..][..n];
        let ([ar, ag, ab], [br, bg, bb]) = (&wide[above], &wide[below]);
        let (ar, ag, ab, br, bg, bb) = (&ar[..n], &ag[..n], &ab[..n], &br[..n], &bg[..n], &bb[..n]);
        let (across, share) = (&across[..n], &shares[(y & 3) as usize][..n]);
        for i in 0..n {
            let (is, a) = (line[i], across[i] * down);
            let mix = |was: u32, above: f32, below: f32| whole((was & 0xFF) as i32 as f32 * (1.0 - a) + (above * (1.0 - w) + below * w) * a + share[i]);
            let alpha = whole((is >> 24) as i32 as f32 * (1.0 - a) + 255.0 * a);
            line[i] = alpha << 24 | mix(is >> 16, ar[i], br[i]) << 16 | mix(is >> 8, ag[i], bg[i]) << 8 | mix(is, ab[i], bb[i]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::fb::Framebuf;

    #[test]
    fn it_lights_the_middle_and_nothing_at_its_ends_or_beside_it() {
        let mut fb = Framebuf::new(120, 80);
        fb.view().fill(0xFF10_1010);
        let place = Rect::new(10, 10, 100, 60);
        fill_glow(&mut fb.view(), place, &[0xFFFF_0000; 4], (2, 2), 0.5, (20.0, 20.0));
        let red = |x, y| fb.pixel(x, y) >> 16 & 0xFF;
        assert!((130..142).contains(&red(60, 40)), "{}", red(60, 40));
        assert!(red(20, 40) < red(25, 40) && red(25, 40) < red(40, 40) && red(10, 40) < 0x14);
        for (x, y) in [(9, 40), (110, 40), (60, 9), (60, 70), (0, 0)] {
            assert_eq!(fb.pixel(x, y), 0xFF10_1010, "{x} {y}");
        }
    }

    /// Between two pixels it passes from the one to the other.
    #[test]
    fn its_colours_pass_into_each_other() {
        let mut fb = Framebuf::new(200, 40);
        fb.view().fill(0xFF00_0000);
        fill_glow(&mut fb.view(), Rect::new(0, 0, 200, 40), &[0xFFFF_0000, 0xFF00_00FF], (2, 1), 1.0, (1.0, 1.0));
        let blue: Vec<u32> = (10..190).map(|x| fb.pixel(x, 20) & 0xFF).collect();
        assert!(blue[0] < 3 && blue[179] > 252, "{blue:?}");
        assert!(blue.windows(2).all(|p| p[1] + 2 >= p[0] && p[1] < p[0] + 6), "{blue:?}");
    }

    #[test]
    fn rejects_a_picture_that_is_not_as_large_as_it_says() {
        let mut fb = Framebuf::new(20, 20);
        for (px, size, r) in [(vec![!0; 3], (2, 2), Rect::new(0, 0, 20, 20)), (vec![], (0, 0), Rect::new(0, 0, 20, 20)), (vec![!0; 4], (2, 2), Rect::new(0, 0, 0, 5))] {
            fill_glow(&mut fb.view(), r, &px, size, 1.0, (1.0, 1.0));
        }
        // And one that lies half outside is cut.
        fill_glow(&mut fb.view().clipped(Rect::new(0, 0, 10, 20)), Rect::new(5, 5, 60, 60), &[!0; 4], (2, 2), 1.0, (1.0, 1.0));
        assert_eq!((fb.pixel(0, 0), fb.pixel(12, 12)), (0, 0));
        assert_ne!(fb.pixel(8, 12), 0);
    }
}
