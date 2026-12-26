//! How a new wallpaper comes to the screen. Many ways are nothing but the
//! moment at which every point of the screen changes ([`Field`]), worked out
//! once; a frame then only looks up how far each point is. In the others the
//! pictures themselves move ([`moves`]). Pure.

use crate::config::Look;
use crate::ui::render::shared;
use std::sync::Arc;

mod moves;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrival {
    /// Another one each time.
    #[default]
    Surprise,
    /// A circle grows out of the card that was picked.
    Ripple,
    /// The card itself does.
    Window,
    /// Drops fall all over the screen.
    Drops,
    Wave,
    Wipe,
    Blinds,
    Tiles,
    Honeycomb,
    /// It is burnt through.
    Burn,
    Swirl,
    Fade,
    /// It is hit, and falls to pieces.
    Shatter,
    /// It is drawn into a hole, winding up.
    BlackHole,
    /// Something falls into it as into water.
    Water,
    /// Both are sides of a cube.
    Cube,
    /// It is turned over like a page.
    Page,
    /// It opens in its middle.
    Doors,
    /// Tiles turn over in space.
    Flip,
    /// Off at the speed of light.
    Warp,
    /// It runs down the screen.
    Melt,
    Glitch,
}

impl Look for Arrival {
    const ALL: &'static [Self] = &[
        Arrival::Surprise,
        Arrival::Shatter,
        Arrival::BlackHole,
        Arrival::Water,
        Arrival::Cube,
        Arrival::Page,
        Arrival::Doors,
        Arrival::Flip,
        Arrival::Warp,
        Arrival::Melt,
        Arrival::Glitch,
        Arrival::Ripple,
        Arrival::Window,
        Arrival::Drops,
        Arrival::Wave,
        Arrival::Wipe,
        Arrival::Blinds,
        Arrival::Tiles,
        Arrival::Honeycomb,
        Arrival::Burn,
        Arrival::Swirl,
        Arrival::Fade,
    ];

    fn name(self) -> &'static str {
        [
            "Surprise me", "Ripple", "Window", "Drops", "Wave", "Wipe", "Blinds", "Tiles", "Honeycomb", "Burn", "Swirl", "Fade", "Shatter", "Black hole", "Water", "Cube", "Page", "Doors", "Flip",
            "Warp", "Melt", "Glitch",
        ][self as usize]
    }
}

impl Arrival {
    /// The one to use this time.
    pub fn this_time(self, seed: u32) -> Self {
        // (A fade is no surprise.)
        let from = &Self::ALL[1..Self::ALL.len() - 1];
        if self == Arrival::Surprise { from[(mixed(seed) as usize) % from.len()] } else { self }
    }
}

/// A number that looks drawn by lot from one that doesn't.
fn mixed(n: u32) -> u32 {
    let n = (n ^ 61 ^ n >> 16).wrapping_mul(9);
    let n = (n ^ n >> 4).wrapping_mul(0x27d4_eb2d);
    n ^ n >> 15
}

fn lot(x: i32, y: i32, seed: u32) -> f32 {
    let n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed;
    (mixed(n) >> 8) as f32 / (1 << 24) as f32
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Clouds: 0 to 1, about so large.
fn cloud(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let (tx, ty) = (smooth(x - fx), smooth(y - fy));
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let line = |y| mix(lot(ix, y, seed), lot(ix + 1, y, seed), tx);
    mix(line(iy), line(iy + 1), ty)
}

/// When each point begins to change, in steps up to [`STEPS`].
pub struct Field {
    w: u32,
    /// Instead of all the rest, if the pictures move.
    moves: Option<moves::Moves>,
    when: Vec<u16>,
    /// The first and the last of each row.
    rows: Vec<(u16, u16)>,
    /// The last of all.
    last: u32,
    /// How many steps a point takes to change.
    soft: u32,
    /// Its rim glows.
    glows: bool,
}

const STEPS: u32 = 1024;

/// How long most take, in seconds.
pub const LASTS_S: f32 = 1.2;

impl Field {
    /// For a screen `w` by `h`; it comes from `from`, in shares of that.
    pub fn new(way: Arrival, (w, h): (u32, u32), from: (f32, f32), seed: u32) -> Self {
        if let Some(moves) = moves::Moves::new(way, (w, h), from, seed) {
            return Self { w, moves: Some(moves), when: Vec::new(), rows: vec![(0, 0); h as usize], last: 0, soft: 1, glows: false };
        }
        let (fw, fh) = (w.max(1) as f32, h.max(1) as f32);
        let (ox, oy) = (from.0.clamp(0.0, 1.0) * fw, from.1.clamp(0.0, 1.0) * fh);
        // To its furthest corner; and what sizes go by.
        let all = ox.max(fw - ox).hypot(oy.max(fh - oy));
        let one = fw.min(fh);
        let far = move |x: f32, y: f32| (x - ox).hypot(y - oy) / all;
        let drops: Vec<(f32, f32, f32)> = (0..11).map(|k| (lot(k, 1, seed) * fw, lot(k, 2, seed) * fh, lot(k, 3, seed) * all * 0.35)).collect();
        // The sides of the window run to those of the screen in one time.
        let side = move |v: f32, o: f32, end: f32| if v > o { (v - o) / (end - o).max(1.0) } else { (o - v) / o.max(1.0) };
        let at = |x: f32, y: f32| -> f32 {
            match way {
                Arrival::Window => side(x, ox, fw).max(side(y, oy, fh)),
                Arrival::Ripple => {
                    let turn = (y - oy).atan2(x - ox);
                    far(x, y) * (1.0 + 0.035 * (turn * 6.0 + seed as f32).sin()) + 0.012 * (far(x, y) * 60.0).sin()
                }
                Arrival::Drops => drops.iter().map(|d| (x - d.0).hypot(y - d.1) + d.2).fold(f32::MAX, f32::min),
                Arrival::Wave => (x + y * 0.25) / one + 0.075 * (y / one * 8.0).sin() + 0.03 * (y / one * 19.0 + 1.0).sin(),
                Arrival::Wipe => x + y * 0.6,
                Arrival::Blinds => {
                    let (slat, on) = ((x * 14.0 / fw).floor(), (x * 14.0 / fw).fract());
                    slat / 14.0 * 1.2 + on
                }
                Arrival::Tiles => {
                    let cell = one / 9.0;
                    let (cx, cy) = ((x / cell).floor(), (y / cell).floor());
                    let on = ((x / cell).fract() - 0.5).abs().max(((y / cell).fract() - 0.5).abs()) * 2.0;
                    far((cx + 0.5) * cell, (cy + 0.5) * cell) + 0.3 * lot(cx as i32, cy as i32, seed) + 0.28 * on
                }
                Arrival::Honeycomb => {
                    let (cx, cy, on) = comb(x, y, one / 14.0);
                    far(cx, cy) + 0.16 * lot(cx as i32, cy as i32, seed) + 0.2 * on
                }
                Arrival::Burn => {
                    let (x, y) = (x / one * 3.2, y / one * 3.2);
                    let clouds = [(1.0, 0.5), (2.1, 0.26), (4.3, 0.15), (9.1, 0.09)];
                    let burns: f32 = clouds.iter().map(|(by, part)| part * cloud(x * by, y * by, seed)).sum();
                    burns + 0.42 * far(x * one / 3.2, y * one / 3.2)
                }
                Arrival::Swirl => {
                    let turn = (y - oy).atan2(x - ox) / std::f32::consts::TAU + 0.5;
                    let arm = (turn * 3.0 + far(x, y) * 2.4).rem_euclid(1.0);
                    // (Without a seam where an arm begins.)
                    far(x, y) + 0.3 * smooth(1.0 - (arm * 2.0 - 1.0).abs())
                }
                // (All at once.)
                _ => 0.0,
            }
        };
        let mut raw = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            raw.extend((0..w).map(|x| at(x as f32 + 0.5, y as f32 + 0.5)));
        }
        let (least, most) = raw.iter().fold((f32::MAX, f32::MIN), |(l, m), &v| (l.min(v), m.max(v)));
        let by = if most > least { (STEPS - 1) as f32 / (most - least) } else { 0.0 };
        let when: Vec<u16> = raw.iter().map(|v| ((v - least) * by) as u16).collect();
        let ends = |row: &[u16]| row.iter().fold((u16::MAX, 0), |(l, m), &v| (l.min(v), m.max(v)));
        let rows = when.chunks_exact(w.max(1) as usize).map(ends).collect();
        let soft = match way {
            Arrival::Surprise | Arrival::Fade => STEPS,
            Arrival::Wipe | Arrival::Wave => 110,
            Arrival::Burn => 46,
            _ => 70,
        };
        let last = when.iter().max().copied().unwrap_or(0).into();
        Self { w, moves: None, when, rows, last, soft, glows: soft < STEPS }
    }

    /// How long it is to take, in seconds.
    pub fn lasts(&self) -> f32 {
        self.moves.as_ref().map_or(LASTS_S, moves::Moves::lasts)
    }

    /// The step it is at when so much of the time is over: a point that begins
    /// `soft` or more before is through.
    fn step(&self, t: f32) -> i32 {
        (t.clamp(0.0, 1.0) * (self.last + self.soft) as f32).ceil() as i32
    }

    /// The rows that are not the same at `t` as they were at `was`.
    pub fn changed(&self, was: f32, t: f32) -> std::ops::Range<u32> {
        if self.moves.is_some() {
            // (All of it is on its way.)
            return 0..if was == t { 0 } else { self.rows.len() as u32 };
        }
        let (was, now) = (self.step(was.min(t)), self.step(was.max(t)));
        let moves = |r: &(u16, u16)| i32::from(r.0) < now && i32::from(r.1) + self.soft as i32 >= was;
        let first = self.rows.iter().position(moves).unwrap_or(0);
        let last = self.rows.iter().rposition(moves).map_or(first, |r| r + 1);
        first as u32..last as u32
    }

    /// Draws rows `rows` as they are at `t`, into those rows of a picture as
    /// wide as the screen; the rim in `glow`. (Where the pictures move, all
    /// rows are drawn.)
    pub fn draw(&self, t: f32, rows: std::ops::Range<u32>, (old, new): (&Arc<Vec<u32>>, &Arc<Vec<u32>>), out: &mut [u32], glow: [u8; 4]) {
        let glow = 0xFF00_0000 | (glow[0] as u32) << 16 | (glow[1] as u32) << 8 | glow[2] as u32;
        if let Some(moves) = &self.moves {
            return moves.draw(t, old, new, out, glow);
        }
        let now = self.step(t);
        let far = |when: i32| ((now - when) * 256 / self.soft as i32).clamp(0, 256) as u32;
        // (All that a step comes to, worked out once.)
        let mix: Vec<(u32, u32)> = (0..STEPS as i32)
            .map(|when| {
                let c = far(when);
                (c, if self.glows { c * (256 - c) / 256 * 3 } else { 0 })
            })
            .collect();
        let w = self.w as usize;
        let (first, last) = (rows.start as usize, (rows.end as usize).min(self.rows.len()));
        let Some(out) = out.get_mut(first * w..last * w).filter(|out| !out.is_empty()) else { return };
        let one = |y: usize, out: &mut [u32]| {
            let row = y * w..(y + 1) * w;
            let (Some(old), Some(new)) = (old.get(row.clone()), new.get(row.clone())) else { return };
            // Most rows are all the one or the other.
            let (first, last) = self.rows[y];
            if far(last.into()) == 256 {
                return out.copy_from_slice(new);
            }
            if far(first.into()) == 0 {
                return out.copy_from_slice(old);
            }
            for (((o, n), when), to) in old.iter().zip(new).zip(&self.when[row]).zip(out) {
                *to = match mix[*when as usize] {
                    (0, _) => *o,
                    (256, _) => *n,
                    (c, 0) => lerp(*o, *n, c),
                    (c, g) => lerp(lerp(*o, *n, c), glow, g.min(256)),
                };
            }
        };
        // All of the screen may be on its way at once: by several threads.
        let threads = shared::threads(out.len() as u64);
        let high = shared::strip((last - first) as u32, threads) as usize;
        shared::share(threads, out.chunks_mut(high * w).enumerate(), |(k, strip)| {
            strip.chunks_exact_mut(w).enumerate().for_each(|(i, row)| one(first + k * high + i, row));
        });
    }
}

/// Packed lerp of opaque pixels, `t` in 0..=256.
fn lerp(a: u32, b: u32, t: u32) -> u32 {
    let rb = ((a & 0x00ff_00ff) * (256 - t) + (b & 0x00ff_00ff) * t) >> 8 & 0x00ff_00ff;
    let g = (((a >> 8) & 0xff) * (256 - t) + ((b >> 8) & 0xff) * t) >> 8 & 0xff;
    0xFF00_0000 | rb | g << 8
}

/// The middle of the comb's cell that a point is in, cells being `size` from
/// their middle to a corner; and how near the cell's rim it is (0 to 1).
fn comb(x: f32, y: f32, size: f32) -> (f32, f32, f32) {
    let (dx, dy) = (size * 3f32.sqrt(), size * 1.5);
    let line = (y / dy).floor();
    let near = [line, line + 1.0].map(|l| {
        let shift = if (l as i32).rem_euclid(2) == 1 { 0.5 } else { 0.0 };
        (((x / dx - shift).round() + shift) * dx, l * dy)
    });
    let far = |c: &(f32, f32)| (x - c.0).hypot(y - c.1);
    let c = if far(&near[0]) <= far(&near[1]) { near[0] } else { near[1] };
    let (ax, ay) = ((x - c.0).abs(), (y - c.1).abs());
    (c.0, c.1, (ax.max(ax * 0.5 + ay * 0.866) / (dx / 2.0)).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u32, u32) = (160, 90);
    const OLD: u32 = 0xFF10_2030;
    const NEW: u32 = 0xFFE0_D0C0;

    fn frame(f: &Field, t: f32) -> Vec<u32> {
        let n = (SIZE.0 * SIZE.1) as usize;
        let mut out = vec![0; n];
        f.draw(t, 0..SIZE.1, (&Arc::new(vec![OLD; n]), &Arc::new(vec![NEW; n])), &mut out, [255, 0, 255, 255]);
        out
    }

    fn ways() -> impl Iterator<Item = (Arrival, Field)> {
        Arrival::ALL.iter().flat_map(|&way| [(0.5, 0.5), (0.1, 1.0)].map(|from| (way, Field::new(way, SIZE, from, 99))))
    }

    #[test]
    fn each_begins_with_the_old_ends_with_the_new_and_goes_on_between() {
        for (way, f) in ways() {
            assert!(frame(&f, 0.0).iter().all(|&p| p == OLD), "{way:?}");
            assert!(frame(&f, 1.0).iter().all(|&p| p == NEW), "{way:?}");
            if f.moves.is_some() {
                continue;
            }
            let done = |t| frame(&f, t).iter().filter(|&&p| p == NEW).count();
            let through: Vec<usize> = (0..=10).map(|k| done(k as f32 / 10.0)).collect();
            assert!(through.is_sorted(), "{way:?}: {through:?}");
            assert!(frame(&f, 0.95).iter().any(|&p| p != NEW), "{way:?}: over before its time");
            // It is neither over at once nor all of it at the end.
            if way != Arrival::Fade && way != Arrival::Surprise {
                let all = (SIZE.0 * SIZE.1) as usize;
                assert!(through[2] < all / 2 && through[8] > all / 4 && through[5] > 0, "{way:?}: {through:?}");
            }
        }
    }

    /// Those that move are lit and shaded too: a point counts as the one it is
    /// more like.
    #[test]
    fn one_that_moves_turns_from_the_old_to_the_new_without_a_leap() {
        let green = |p: u32| (p >> 8 & 0xFF) as i32;
        for (way, f) in ways().filter(|(_, f)| f.moves.is_some()) {
            let new = |t| frame(&f, t).iter().filter(|&&p| green(p) > (green(OLD) + green(NEW)) / 2).count() as f32 / (SIZE.0 * SIZE.1) as f32;
            assert!(new(0.12) < 0.45 && new(0.9) > 0.55, "{way:?}: {} {}", new(0.12), new(0.9));
            // What is on screen before it and after it goes over into it.
            let off = |a: Vec<u32>, b: u32| a.iter().map(|&p| (green(p) - green(b)).abs() as f32).sum::<f32>() / a.len() as f32;
            let (first, last) = (off(frame(&f, 0.01), OLD), off(frame(&f, 0.995), NEW));
            assert!(first < 12.0 && last < 12.0, "{way:?}: {first} {last}");
            assert!(f.lasts() >= LASTS_S * 0.9 && f.lasts() < 2.0, "{way:?}");
        }
    }

    /// So large a one is drawn by several threads: that shows nowhere.
    #[test]
    fn a_large_one_is_the_same_as_row_by_row() {
        let (w, h) = (700, 500);
        let n = (w * h) as usize;
        let old: Arc<Vec<u32>> = Arc::new((0..n as u32).map(|i| 0xFF00_0000 | i).collect());
        let new: Arc<Vec<u32>> = Arc::new(old.iter().map(|p| p ^ 0x00FF_F0F0).collect());
        for way in [Arrival::Honeycomb, Arrival::Fade] {
            let f = Field::new(way, (w, h), (0.3, 0.6), 7);
            let (mut at_once, mut by_row) = (vec![1; n], vec![1; n]);
            f.draw(0.5, 20..h - 3, (&old, &new), &mut at_once, [9, 99, 199, 255]);
            (20..h - 3).for_each(|y| f.draw(0.5, y..y + 1, (&old, &new), &mut by_row, [9, 99, 199, 255]));
            assert!(at_once == by_row, "{way:?}");
            assert!(at_once[..(20 * w) as usize].iter().all(|&p| p == 1), "only the rows it is to");
        }
    }

    /// On a large screen what is under way is drawn half as large: it is the
    /// same picture, and all of the screen is drawn.
    #[test]
    fn a_very_large_one_looks_as_a_smaller_one_does() {
        let shade = |(w, h): (u32, u32), by: u32| Arc::new((0..w * h).map(|i| 0xFF00_0000 | (i % w * 200 / w) << 16 | (i / w * 200 / h) << 8 | by).collect::<Vec<u32>>());
        let of = |way, (w, h): (u32, u32)| {
            let mut out = vec![0; (w * h) as usize];
            Field::new(way, (w, h), (0.4, 0.6), 7).draw(0.45, 0..h, (&shade((w, h), 20), &shade((w, h), 230)), &mut out, [255, 200, 90, 255]);
            assert!(out.iter().all(|&p| p >> 24 == 0xFF), "{way:?} {w}");
            out
        };
        for way in [Arrival::Water, Arrival::Cube, Arrival::Page, Arrival::Doors] {
            let (large, small) = (of(way, (2101, 1301)), of(way, (1050, 650)));
            let off = |x: u32, y: u32| {
                let (a, b) = (large[(y * 2 * 2101 + x * 2) as usize], small[(y * 1050 + x) as usize]);
                (0..3).map(|k| (a >> (8 * k) & 0xFF).abs_diff(b >> (8 * k) & 0xFF)).max().unwrap()
            };
            let unlike = (0..650).flat_map(|y| (0..1050).map(move |x| (x, y))).filter(|&(x, y)| off(x, y) > 24).count();
            assert!(unlike < 1050 * 650 / 50, "{way:?}: {unlike}");
        }
    }

    #[test]
    fn rejects_rows_and_pictures_that_are_not_there() {
        let f = Field::new(Arrival::Wipe, SIZE, (0.5, 0.5), 1);
        let mut out = vec![1; 160 * 90];
        let [old, new] = [OLD, NEW].map(|c| Arc::new(vec![c; 160 * 90]));
        let short = Arc::new(vec![OLD; 10]);
        for rows in [90..95, 50..50, 200..300] {
            f.draw(0.5, rows, (&old, &new), &mut out, [0; 4]);
        }
        for f in ways().map(|w| w.1).chain([f]) {
            f.draw(0.5, 0..90, (&short, &short), &mut out, [0; 4]);
            f.draw(0.5, 0..90, (&old, &new), &mut out[..500], [0; 4]);
        }
        assert!(out.iter().all(|&p| p == 1));
    }

    /// What is drawn again is all that changed: the rest is still on screen.
    #[test]
    fn the_rows_said_to_change_are_all_that_do() {
        for (way, f) in ways() {
            for (was, t) in [(0.0, 0.1), (0.3, 0.35), (0.8, 0.97), (0.95, 1.0), (0.5, 0.5)] {
                let (a, b, rows) = (frame(&f, was), frame(&f, t), f.changed(was, t));
                for y in (0..SIZE.1).filter(|y| !rows.contains(y)) {
                    let row = (y * SIZE.0) as usize..((y + 1) * SIZE.0) as usize;
                    assert_eq!(a[row.clone()], b[row], "{way:?} {was} to {t}, row {y} of {rows:?}");
                }
            }
        }
    }

    #[test]
    fn it_comes_out_of_the_card_that_was_picked() {
        for way in [Arrival::Ripple, Arrival::Window, Arrival::Honeycomb] {
            let f = Field::new(way, SIZE, (0.25, 0.9), 4);
            let now = frame(&f, 0.3);
            let at = |x: f32, y: f32| now[((y * 89.0) as u32 * SIZE.0 + (x * 159.0) as u32) as usize];
            assert_eq!((at(0.25, 0.9), at(1.0, 0.0)), (NEW, OLD), "{way:?}");
        }
    }

    #[test]
    fn a_surprise_is_any_of_the_others_and_what_is_chosen_is_that() {
        let seen: std::collections::BTreeSet<_> = (0..400).map(|s| Arrival::Surprise.this_time(s) as u8).collect();
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), (1..22).filter(|&k| k != Arrival::Fade as u8).collect::<Vec<_>>());
        assert_eq!(Arrival::Burn.this_time(7), Arrival::Burn);
    }

    #[test]
    fn a_screen_of_no_size_is_no_trouble() {
        for &way in Arrival::ALL {
            let f = Field::new(way, (0, 0), (0.5, 0.5), 0);
            f.draw(0.5, 0..10, (&Arc::default(), &Arc::default()), &mut [], [0; 4]);
            assert_eq!(f.changed(0.0, 1.0), 0..0);
        }
    }

    /// Every way at some moments: `XIQ_PREVIEW=/x.ppm cargo test arrival_preview -- --ignored`
    /// (XIQ_PICTURES: two of them, a `:` between; XIQ_WAYS: the first and the
    /// last of `ALL`, a `:` between.)
    #[test]
    #[ignore]
    fn arrival_preview() {
        let Ok(to) = std::env::var("XIQ_PREVIEW") else { return };
        let (w, h) = (512, 288);
        let two = |name: &str| std::env::var(name).ok().and_then(|v| v.split_once(':').map(|(a, b)| (a.to_string(), b.to_string())));
        let shade = |a: [u32; 3], b: [u32; 3]| -> Arc<Vec<u32>> {
            Arc::new((0..w * h).map(|i| (0..3).fold(0xFF, |c, k| (c << 8) | ((a[k] * (i / w) + b[k] * (h - i / w)) / h))).collect())
        };
        let picture = |path: &str| crate::services::wallpaper::small(std::path::Path::new(path)).unwrap();
        let (old, new) = two("XIQ_PICTURES").map_or_else(|| (shade([30, 60, 110], [140, 170, 200]), shade([120, 50, 30], [240, 190, 90])), |(a, b)| (picture(&a), picture(&b)));
        let of = two("XIQ_WAYS").and_then(|(a, b)| Some(a.parse().ok()?..=b.parse().ok()?)).unwrap_or(1..=Arrival::ALL.len() - 1);
        let times = [0.08, 0.2, 0.35, 0.5, 0.65, 0.8, 0.92];
        let mut fb = crate::ui::render::fb::Framebuf::new((w + 8) * times.len() as u32, (h + 8) * of.clone().count() as u32);
        for (line, &way) in Arrival::ALL[of].iter().enumerate() {
            let f = Field::new(way, (w, h), (0.45, 0.6), 5);
            for (k, t) in times.into_iter().enumerate() {
                let mut out = vec![0; (w * h) as usize];
                f.draw(t, 0..h, (&old, &new), &mut out, [255, 220, 170, 255]);
                let at = crate::ui::render::fb::Rect::new(k as u32 * (w + 8), line as u32 * (h + 8), w, h);
                fb.view().blit_rounded(at, 0.0, &out);
            }
        }
        fb.save_ppm(&to);
    }

    /// `cargo test --release bench_arrival -- --ignored --nocapture`
    /// (XIQ_LARGE=1: on a screen of 2560 by 1600.)
    #[test]
    #[ignore]
    fn bench_arrival() {
        let (w, h) = if std::env::var_os("XIQ_LARGE").is_some() { (2560, 1600) } else { (1920, 1080) };
        let (old, new, mut out) = (Arc::new(vec![OLD; w * h]), Arc::new(vec![NEW; w * h]), vec![0; w * h]);
        for &way in &Arrival::ALL[1..] {
            let t = std::time::Instant::now();
            let f = Field::new(way, (w as u32, h as u32), (0.5, 0.9), 5);
            let made = t.elapsed();
            let t = std::time::Instant::now();
            let (mut rows, mut most) = (0, std::time::Duration::ZERO);
            for k in 1..=60 {
                let one = std::time::Instant::now();
                // (As it goes on the screen: slow at first and at last.)
                let [was, now] = [k - 1, k].map(|k| crate::ui::anim::Ease::InOutSine.apply(k as f32 / 60.0));
                let r = f.changed(was, now);
                rows += r.len();
                f.draw(now, r, (&old, &new), &mut out, [255; 4]);
                most = most.max(one.elapsed());
            }
            eprintln!("{way:?}: made in {made:?}, a frame {:?}, at most {most:?}, {} rows", t.elapsed() / 60, rows / 60);
        }
    }
}
