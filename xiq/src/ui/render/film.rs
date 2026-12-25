//! Pictures, or bars, side by side: cut off at both ends of the strip they are
//! in, and slid along it by less than a pixel.

use std::sync::Arc;

use super::fb::{premul, Buf, Rect};
use crate::config::Rgba;

/// All of one size, `size`, and as high as the strip; each fills `wide` px,
/// the first from `from` px right of the strip's left edge, or left of it.
/// Where there is none, nothing is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub size: (u32, u32),
    pub from: f32,
    pub wide: f32,
    pub each: Vec<Option<Arc<Vec<u32>>>>,
}

/// Bars around the middle of a strip, `wide` px from one to the next as in a
/// [`Film`]: how much of its height each has, and its colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Bars {
    pub from: f32,
    pub wide: f32,
    pub each: Vec<(f32, Rgba)>,
}

pub fn fill_bars(buf: &mut Buf, r: Rect, bars: &Bars) {
    if bars.wide <= 0.0 {
        return;
    }
    let gap = (bars.wide / 5.0).clamp(0.5, 1.5);
    let cover = |from: f32, to: f32| (to - from).clamp(0.0, 1.0);
    let middle = r.h as f32 / 2.0;
    for x in 0..r.w {
        let left = x as f32 - bars.from;
        // (A pixel may have the end of one bar in it and the start of another.)
        for n in (left / bars.wide).floor() as i32..=((left + 1.0) / bars.wide).floor() as i32 {
            let Some(&(high, color)) = usize::try_from(n).ok().and_then(|n| bars.each.get(n)) else { continue };
            let n = n as f32;
            let across = cover(left.max(n * bars.wide), (left + 1.0).min((n + 1.0) * bars.wide - gap));
            if across == 0.0 {
                continue;
            }
            let half = (high * middle).max(0.75);
            let c = premul(color);
            for y in (middle - half).floor().max(0.0) as u32..((middle + half).ceil() as u32).min(r.h) {
                let down = cover((y as f32).max(middle - half), (y as f32 + 1.0).min(middle + half));
                buf.blend_cov(r.x + x, r.y + y, c, (across * down * 255.0).round() as u8);
            }
        }
    }
}

type Tap = (u32, u32, u32);

/// The two pixels next to `at` out of `count`, and how much of the second.
fn tap(at: f32, count: u32) -> Tap {
    let at = at.clamp(0.0, (count - 1) as f32);
    let a = at.floor();
    (a as u32, (a as u32 + 1).min(count - 1), ((at - a) * 256.0) as u32)
}

pub fn fill_film(buf: &mut Buf, r: Rect, radius: f32, film: &Film) {
    let (sw, sh) = film.size;
    if r.w == 0 || r.h == 0 || sw == 0 || sh == 0 || film.wide <= 0.0 {
        return;
    }
    // Source px for each of ours: it covers its place, in its own shape.
    let k = (sw as f32 / film.wide).min(sh as f32 / r.h as f32);
    let (ox, oy) = ((sw as f32 - film.wide * k) / 2.0, (sh as f32 - r.h as f32 * k) / 2.0);
    let whole = (sw * sh) as usize;
    let columns: Vec<Option<(&[u32], Tap)>> = (0..r.w)
        .map(|x| {
            let along = x as f32 + 0.5 - film.from;
            let n = (along / film.wide).floor();
            let px = film.each.get(if n < 0.0 { usize::MAX } else { n as usize })?.as_ref()?;
            let at = ox + (along - n * film.wide) * k - 0.5;
            (px.len() >= whole).then(|| (px.as_slice(), tap(at, sw)))
        })
        .collect();
    let rows: Vec<Tap> = (0..r.h).map(|y| tap(oy + (y as f32 + 0.5) * k - 0.5, sh)).collect();
    let mix = |a: u32, b: u32, w: u32| -> u32 {
        let rb = ((a & 0x00ff00ff) * (256 - w) + (b & 0x00ff00ff) * w) >> 8 & 0x00ff00ff;
        let ag = (((a >> 8) & 0x00ff00ff) * (256 - w) + ((b >> 8) & 0x00ff00ff) * w) & 0xff00ff00;
        rb | ag
    };
    buf.round_rect_with(r, radius, |b, x, y, cov| {
        let Some((px, (x0, x1, wx))) = columns[x as usize] else { return };
        let (y0, y1, wy) = rows[y as usize];
        let row = |y: u32| &px[(y * sw) as usize..];
        let top = mix(row(y0)[x0 as usize], row(y0)[x1 as usize], wx);
        let bottom = mix(row(y1)[x0 as usize], row(y1)[x1 as usize], wx);
        b.blend_cov(r.x + x, r.y + y, mix(top, bottom, wy), cov);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::fb::Framebuf;

    fn plain(c: u32) -> Option<Arc<Vec<u32>>> {
        Some(Arc::new(vec![0xFF00_0000 | c; 32]))
    }

    #[test]
    fn pictures_are_cut_off_at_both_ends_and_a_missing_one_is_left_out() {
        let film = Film { size: (8, 4), from: -6.0, wide: 10.0, each: vec![plain(1), plain(2), None, plain(4)] };
        let mut fb = Framebuf::new(40, 6);
        fb.view().fill(0xFF00_0009);
        fill_film(&mut fb.view(), Rect::new(2, 1, 32, 4), 0.0, &film);
        let row: Vec<u32> = (0..40).map(|x| fb.pixel(x, 3) & 0xFF).collect();
        let want = [vec![9; 2], vec![1; 4], vec![2; 10], vec![9; 10], vec![4; 8], vec![9; 6]].concat();
        assert_eq!(row, want);
        assert_eq!(fb.pixel(10, 0) & 0xFF, 9, "nothing above it");
    }

    #[test]
    fn a_bar_is_the_same_wherever_it_is_slid_to() {
        let color = [255, 255, 255, 255];
        let seen = |from: f32| {
            let mut fb = Framebuf::new(40, 12);
            fb.view().fill(0xFF00_0000);
            fill_bars(&mut fb.view(), Rect::new(2, 1, 36, 10), &Bars { from, wide: 5.0, each: vec![(1.0, color), (0.5, color), (0.0, color)] });
            let light = |x: std::ops::Range<u32>| x.flat_map(|x| (0..12).map(move |y| (x, y))).map(|(x, y)| fb.pixel(x, y) & 0xFF).sum::<u32>() as f32 / 255.0;
            (light(0..40), light(0..2), fb.pixel(3, 5) & 0xFF)
        };
        let (all, outside, _) = seen(0.0);
        // Four wide and ten, five and one and a half high.
        assert!((all - 4.0 * 16.5).abs() < 0.3 && outside == 0.0, "{all}");
        for from in [0.3, 7.5, 12.9] {
            assert!((seen(from).0 - all).abs() < 0.5, "{from}: {}", seen(from).0);
        }
        // Cut off at the left.
        assert!((seen(-2.0).0 - (all - 20.0)).abs() < 0.3);
        assert_eq!(seen(-2.0).1, 0.0);
    }

    #[test]
    fn it_slides_by_parts_of_a_pixel() {
        // From dark to light along the picture, drawn as large as it is.
        let slope = Some(Arc::new((0..32).map(|i| 0xFF00_0000 | ((i % 8) * 32)).collect::<Vec<u32>>()));
        let at = |from: f32| {
            let mut fb = Framebuf::new(8, 4);
            fill_film(&mut fb.view(), Rect::new(0, 0, 8, 4), 0.0, &Film { size: (8, 4), from, wide: 8.0, each: vec![slope.clone(); 2] });
            fb.pixel(4, 2) & 0xFF
        };
        assert_eq!([at(0.0), at(-0.25), at(-0.5), at(-1.0)], [128, 136, 144, 160]);
    }
}
