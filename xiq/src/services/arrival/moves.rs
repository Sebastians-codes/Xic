//! The ways a new wallpaper comes in which the two pictures move: they break,
//! bend, turn in space. What does not depend on the time is worked out once.
//! Pure.

use super::{cloud, lerp, lot, smooth, Arrival};
use crate::ui::render::fb::Buf;
use crate::ui::render::quad::{fill_quad, halved, Paint, Within};
use crate::ui::render::shared;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

type P = (f32, f32);
type Px = Arc<Vec<u32>>;

const DARK: u32 = 0xFF06_070B;
const WHITE: u32 = 0xFFFF_FFFF;

/// On a screen of more pixels than this, what is under way is drawn half as
/// large: nothing in it holds still enough to tell, and it keeps up with the
/// screen.
const MANY: u32 = 2_500_000;

/// A way in which they move, on a screen `w` by `h`.
pub(super) struct Moves {
    way: Arrival,
    w: u32,
    h: u32,
    /// Where it comes from, and how far the furthest corner is from there.
    from: P,
    all: f32,
    /// The shorter side: what sizes go by.
    one: f32,
    seed: u32,
    /// How far each point is from there, if that is asked for.
    far: Vec<u16>,
    shards: Vec<Shard>,
    /// Of each column, when it begins to melt.
    drips: Vec<f32>,
    /// The same on a screen half as large, for a large one, and the two
    /// pictures that large.
    half: Option<Box<Moves>>,
    small: OnceLock<(Px, Px)>,
}

/// A piece of the broken picture.
struct Shard {
    at: [P; 3],
    middle: P,
    /// Of all the time, how much is over as it comes loose.
    loose: f32,
    /// How it flies off, in screens, and how much of a turn it does and about
    /// what it tumbles.
    off: P,
    turn: f32,
    tumble: f32,
    about: f32,
    /// How near it comes.
    near: f32,
}

/// From 0 at `a` to 1 at `b`, gently.
fn ease(a: f32, b: f32, v: f32) -> f32 {
    smooth(((v - a) / (b - a)).clamp(0.0, 1.0))
}

fn part(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 256.0) as u32
}

/// `c` that much (of 256) lighter, or darker below 0.
fn lit(c: u32, by: i32) -> u32 {
    match by {
        0 => c,
        1.. => lerp(c, WHITE, by.min(256) as u32),
        _ => lerp(c, 0xFF00_0000, by.max(-256).unsigned_abs()),
    }
}

/// The four parts of a colour with room between them, so that all can be
/// multiplied at once; and back.
#[inline]
fn spread(c: u32) -> u64 {
    let c = u64::from(c);
    (c | c << 24) & 0x00FF_00FF_00FF_00FF
}

#[inline]
fn packed(s: u64) -> u32 {
    (s | s >> 24) as u32
}

/// What is between four pixels, by 256ths to the right and down.
#[inline]
fn between([a, b, c, d]: [u32; 4], wx: u64, wy: u64) -> u32 {
    let both = (wx * wy) >> 8;
    let sum = spread(a) * (256 + both - wx - wy) + spread(b) * (wx - both) + spread(c) * (wy - both) + spread(d) * both;
    packed(sum >> 8 & 0x00FF_00FF_00FF_00FF)
}

/// A picture as large as the screen, to be looked up between its pixels.
#[derive(Clone, Copy)]
struct Look<'a> {
    px: &'a [u32],
    w: usize,
    h: usize,
}

impl Look<'_> {
    fn has(&self, x: f32, y: f32) -> bool {
        x >= 0.0 && y >= 0.0 && x < self.w as f32 && y < self.h as f32
    }

    /// What is at a place (pixels lie about their middles); beyond its edge
    /// there is that of the edge.
    #[inline]
    fn at(&self, x: f32, y: f32) -> u32 {
        let (x, y) = ((x - 0.5).clamp(0.0, (self.w - 1) as f32), (y - 0.5).clamp(0.0, (self.h - 1) as f32));
        let (ix, iy) = (x as usize, y as usize);
        let (wx, wy) = (((x - ix as f32) * 256.0) as u64, ((y - iy as f32) * 256.0) as u64);
        let (up, right) = (iy * self.w + ix, usize::from(ix + 1 < self.w));
        let low = if iy + 1 < self.h { up + self.w } else { up };
        between([self.px[up], self.px[up + right], self.px[low], self.px[low + right]], wx, wy)
    }

    /// The pixel nearest to a place; beyond its edge it is seen in a mirror.
    #[inline]
    fn near(&self, x: f32, y: f32) -> u32 {
        let fold = |v: f32, n: usize| {
            let (v, n) = (v as i32 - i32::from(v < 0.0), n as i32);
            (if v < 0 { -1 - v } else if v >= n { 2 * n - 1 - v } else { v }).clamp(0, n - 1) as usize
        };
        self.px[fold(y, self.h) * self.w + fold(x, self.w)]
    }
}

impl Moves {
    /// `None` for a way in which nothing moves.
    pub fn new(way: Arrival, (w, h): (u32, u32), from: P, seed: u32) -> Option<Self> {
        use Arrival::*;
        if !matches!(way, Shatter | BlackHole | Water | Cube | Page | Doors | Flip | Warp | Melt | Glitch) {
            return None;
        }
        let (fw, fh) = (w as f32, h as f32);
        let (ox, oy) = (from.0.clamp(0.0, 1.0) * fw, from.1.clamp(0.0, 1.0) * fh);
        let all = ox.max(fw - ox).hypot(oy.max(fh - oy)).max(1.0);
        let mut m = Self { way, w, h, from: (ox, oy), all, one: fw.min(fh).max(1.0), seed, far: Vec::new(), shards: Vec::new(), drips: Vec::new(), half: None, small: OnceLock::new() };
        if matches!(way, Water | BlackHole) {
            m.far = (0..h).flat_map(|y| (0..w).map(move |x| ((x as f32 + 0.5 - ox).hypot(y as f32 + 0.5 - oy)) as u16)).collect();
        }
        if way == Shatter {
            m.shards = m.broken();
        }
        if way == Melt {
            // Broad runs, thin ones among them.
            let at = |x: f32, by: f32| cloud(x / fw * by, 0.5, seed);
            m.drips = (0..w).map(|x| x as f32).map(|x| 0.5 * at(x, 7.0) + 0.32 * at(x + fw, 23.0) + 0.18 * at(x + 2.0 * fw, 61.0)).collect();
        }
        // (The others are drawn as fast as that.)
        if w.saturating_mul(h) > MANY && !matches!(way, Warp | Melt | Glitch) {
            m.half = Self::new(way, (w / 2, h / 2), from, seed).map(Box::new);
        }
        Some(m)
    }

    /// How long it takes, in seconds.
    pub fn lasts(&self) -> f32 {
        match self.way {
            Arrival::Shatter | Arrival::BlackHole | Arrival::Water => 1.7,
            Arrival::Glitch => 1.1,
            _ => 1.45,
        }
    }

    /// Draws all of it as it is at `t`.
    pub fn draw(&self, t: f32, old: &Px, new: &Px, out: &mut [u32], glow: u32) {
        let n = (self.w * self.h) as usize;
        if n == 0 || old.len() < n || new.len() < n || out.len() < n {
            return;
        }
        let out = &mut out[..n];
        if t <= 0.0 || t >= 1.0 {
            return out.copy_from_slice(&if t <= 0.0 { old } else { new }[..n]);
        }
        if let Some(half) = self.half.as_ref().filter(|_| (0.01..0.99).contains(&t)) {
            let small = |px: &Px| Arc::new(halved(px, self.w, self.h));
            let (old, new) = self.small.get_or_init(|| {
                std::thread::scope(|s| {
                    let new = s.spawn(|| small(new));
                    (small(old), new.join().unwrap_or_default())
                })
            });
            let mut drawn = vec![0; (half.w * half.h) as usize];
            half.draw(t, old, new, &mut drawn, glow);
            return self.twice(&drawn, half.w as usize, out);
        }
        let of = |px| Look { px, w: self.w as usize, h: self.h as usize };
        let both = (of(&old[..n]), of(&new[..n]));
        match self.way {
            Arrival::Water => self.water(t, both, out),
            Arrival::BlackHole => self.black_hole(t, both, out, glow),
            Arrival::Warp => self.warp(t, both, out),
            Arrival::Melt => self.melt(t, both, out, glow),
            Arrival::Glitch => self.glitch(t, both, out),
            Arrival::Page => self.page(t, both, out),
            Arrival::Shatter => self.shatter(t, both, out),
            Arrival::Cube => self.cube(t, (old, new), out),
            Arrival::Doors => self.doors(t, (old, new), out),
            _ => self.flip(t, (old, new), out),
        }
    }

    /// Has each row drawn, by several threads.
    fn rows(&self, out: &mut [u32], each: impl Fn(u32, &mut [u32]) + Sync) {
        let (w, threads) = (self.w as usize, shared::threads(out.len() as u64));
        let high = shared::strip(self.h, threads);
        shared::share(threads, out.chunks_mut(high as usize * w).enumerate(), |(k, strip)| {
            strip.chunks_exact_mut(w).zip(k as u32 * high..).for_each(|(row, y)| each(y, row));
        });
    }

    /// What was drawn half as large, `w` wide, as large as all of it is.
    fn twice(&self, small: &[u32], w: usize, out: &mut [u32]) {
        let mid = |a: u32, b: u32| (a & b) + ((a ^ b) >> 1 & 0x7F7F_7F7F);
        // (Three parts of the one it lies in, one of the one beside that.)
        let most = |a: u32, b: u32| mid(a, mid(a, b));
        let line = |y: usize| &small[y * w..(y + 1) * w];
        let last = small.len() / w - 1;
        self.rows(out, |y, row| {
            let y = y as usize;
            let near = (y / 2).min(last);
            let beside = if y.is_multiple_of(2) { near.saturating_sub(1) } else { (near + 1).min(last) };
            let mixed: Vec<u32> = line(near).iter().zip(line(beside)).map(|(a, b)| most(*a, *b)).collect();
            let before = mixed[..1].iter().chain(&mixed);
            let after = mixed[1..].iter().chain(&mixed[w - 1..]);
            for (((to, a), l), r) in row.as_chunks_mut::<2>().0.iter_mut().zip(&mixed).zip(before).zip(after) {
                *to = [most(*a, *l), most(*a, *r)];
            }
            if row.len() % 2 == 1 {
                row[2 * w..].fill(mixed[w - 1]);
            }
        });
    }

    /// Has the colour at the middle of each block of `n` by `n` pixels worked
    /// out, by several threads.
    fn blocks(&self, out: &mut [u32], n: usize, each: impl Fn(f32, f32) -> u32 + Sync) {
        let (w, threads) = (self.w as usize, shared::threads(out.len() as u64));
        let high = (shared::strip(self.h, threads) as usize).next_multiple_of(n);
        shared::share(threads, out.chunks_mut(high * w).enumerate(), |(k, strip)| {
            for (line, rows) in strip.chunks_mut(n * w).enumerate() {
                let y = (k * high + line * n) as f32 + n as f32 / 2.0;
                let (first, others) = rows.split_at_mut(w);
                for (i, to) in first.chunks_mut(n).enumerate() {
                    to.fill(each((i * n) as f32 + n as f32 / 2.0, y));
                }
                others.chunks_exact_mut(w).for_each(|row| row.copy_from_slice(first));
            }
        });
    }

    /// Something falls into it: rings run off, and behind the first of them
    /// it is the new picture that they bend.
    fn water(&self, t: f32, (old, new): (Look, Look), out: &mut [u32]) {
        let (band, wave) = (self.all * 0.6, self.one * 0.11);
        let front = t * (self.all + band);
        let high = self.one * 0.05 * (1.0 - t * t);
        // By how far off a point is: what it is moved by, how much of it is
        // new, and the light on the water there.
        let by_far: Vec<(f32, u32, i32)> = (0..self.all as usize + 2)
            .map(|d| {
                let (d, behind) = (d as f32 + 0.5, front - d as f32);
                if behind <= 0.0 {
                    return (0.0, 0, 0);
                }
                let there = ease(0.0, wave * 0.4, behind) * (1.0 - behind / band).max(0.0).powi(2);
                let (sin, cos) = (behind / wave * TAU).sin_cos();
                ((high * there * sin / d).clamp(-0.4, 0.4), part(behind / wave), (there * cos * if cos > 0.0 { 46.0 } else { 70.0 }) as i32)
            })
            .collect();
        let (ox, oy) = self.from;
        self.rows(out, |y, row| {
            let first = (y * self.w) as usize;
            let dy = y as f32 + 0.5 - oy;
            for (x, to) in row.iter_mut().enumerate() {
                let (push, mix, light) = by_far[self.far[first + x] as usize];
                *to = if push == 0.0 && light == 0 && (mix == 0 || mix == 256) {
                    if mix == 0 { old.px[first + x] } else { new.px[first + x] }
                } else {
                    let dx = x as f32 + 0.5 - ox;
                    let (sx, sy) = (ox + dx * (1.0 + push), oy + dy * (1.0 + push));
                    let c = match mix {
                        0 => old.at(sx, sy),
                        256 => new.at(sx, sy),
                        _ => lerp(old.at(sx, sy), new.at(sx, sy), mix),
                    };
                    lit(c, light)
                };
            }
        });
    }

    /// The old one is drawn into a hole, winding up as it goes; light runs
    /// around that, and the new one is bent by it until it is gone.
    fn black_hole(&self, t: f32, (old, new): (Look, Look), out: &mut [u32], glow: u32) {
        let left = (1.0 - ease(0.0, 0.92, t)).max(1e-3);
        let (size, bent) = (self.all * left, 1.0 - t);
        let hole = self.one * 0.13 * ease(0.0, 0.25, t) * (1.0 - ease(0.8, 0.98, t));
        struct At {
            /// How the old picture and the new one are turned and drawn in.
            old: P,
            new: P,
            /// The new one is as good as in its place.
            still: bool,
            dark: u32,
            light: u32,
        }
        let by_far: Vec<At> = (0..self.all as usize + 2)
            .map(|d| {
                let d = d as f32 + 0.5;
                let inner = (1.0 - d / size).max(0.0);
                let wound = 1.6 * t * t + 7.5 * t * inner * inner * inner;
                let (sin, cos) = wound.sin_cos();
                let pull = 1.0 / left;
                let close = (-(d / (self.all * 0.2))).exp() * bent;
                let (nsin, ncos) = (3.4 * close).sin_cos();
                let drawn = 1.0 + 0.7 * close;
                let ring = (-((d - hole * 1.16) / (hole * 0.2 + 1.0)).powi(2)).exp() + 0.35 * (-((d - hole).max(0.0) / (hole * 1.1 + 1.0))).exp();
                At {
                    old: (cos * pull, sin * pull),
                    new: (ncos * drawn, nsin * drawn),
                    still: d * close * 3.5 < 0.4,
                    dark: if hole > 1.0 { 256 - part((d - hole) / 1.5 + 0.5) } else { 0 },
                    light: if hole > 1.0 { part(ring.min(1.0) * (hole / (self.one * 0.13)).min(1.0)) } else { 0 },
                }
            })
            .collect();
        let (ox, oy) = self.from;
        // The side of the ring that comes towards you is the brighter one, and
        // that runs around.
        let (run_y, run_x) = (t * 9.0).sin_cos();
        self.rows(out, |y, row| {
            let first = (y * self.w) as usize;
            let dy = y as f32 + 0.5 - oy;
            for (x, to) in row.iter_mut().enumerate() {
                let at = &by_far[self.far[first + x] as usize];
                if at.dark == 256 {
                    *to = 0xFF00_0000;
                    continue;
                }
                let dx = x as f32 + 0.5 - ox;
                let turned = |(cos, sin): P| (ox + dx * cos - dy * sin, oy + dx * sin + dy * cos);
                let (sx, sy) = turned(at.old);
                let c = if old.has(sx, sy) {
                    old.at(sx, sy)
                } else if at.still {
                    new.px[first + x]
                } else {
                    let (sx, sy) = turned(at.new);
                    new.at(sx, sy)
                };
                let c = if at.light > 0 {
                    let side = ((dx * run_x + dy * run_y) / f32::from(self.far[first + x]).max(1.0)).clamp(-1.0, 1.0);
                    let light = at.light as f32 * (0.62 + 0.38 * side);
                    // (White where it is hottest.)
                    lerp(lerp(c, glow, light as u32), WHITE, ((light - 130.0).max(0.0) * 1.5) as u32)
                } else {
                    c
                };
                *to = if at.dark > 0 { lerp(c, 0xFF00_0000, at.dark) } else { c };
            }
        });
    }

    /// Off at the speed of light: the old one flies past, the new one comes to
    /// a stop.
    fn warp(&self, t: f32, (old, new): (Look, Look), out: &mut [u32]) {
        let mix = part(ease(0.36, 0.62, t));
        // How large each is, and how far its light is drawn out.
        let (go, come) = (1.0 / (1.0 + 5.0 * t * t * t), 1.0 / (1.0 - 0.42 * (1.0 - ease(0.3, 1.0, t))));
        let speed = (t * PI).sin().powi(2);
        let (stretch, flash) = (0.055 * speed, (56.0 * speed) as i32);
        let (ox, oy) = self.from;
        // Several times over, further out each time: so blurred, a block of
        // some pixels can be of one colour.
        let far = |px: &Look, by: f32, x: f32, y: f32| {
            let one = |k: f32| px.near(ox + x * by * (1.0 - k * stretch), oy + y * by * (1.0 - k * stretch));
            between([one(0.0), one(1.0), one(2.0), one(3.0)], 128, 128)
        };
        let block = match stretch * self.all {
            ..1.5 => 1,
            ..12.0 => 2,
            _ => 3,
        };
        self.blocks(out, block, |x, y| {
            let (dx, dy) = (x - ox, y - oy);
            let of = |px: &Look, by: f32| if block == 1 { px.at(ox + dx * by, oy + dy * by) } else { far(px, by, dx, dy) };
            let c = match mix {
                0 => of(&old, go),
                256 => of(&new, come),
                _ => lerp(of(&old, go), of(&new, come), mix),
            };
            // Brightest where all of it comes from.
            lit(c, (flash - ((dx.abs() + dy.abs()) / self.all * 100.0) as i32).max(0))
        });
    }

    /// The old one runs down the screen.
    fn melt(&self, t: f32, (old, new): (Look, Look), out: &mut [u32], glow: u32) {
        let edge = (self.one * 0.03).max(2.0) as i32;
        let down: Vec<i32> = self
            .drips
            .iter()
            .map(|wait| {
                let t = (t * 1.75 - wait * 0.75).clamp(0.0, 1.0);
                (t * t * (self.h as f32 + edge as f32)) as i32
            })
            .collect();
        let w = self.w as usize;
        self.rows(out, |y, row| {
            let first = y as usize * w;
            for (x, (to, down)) in row.iter_mut().zip(&down).enumerate() {
                let above = *down - y as i32;
                *to = if above <= 0 {
                    // It thickens towards its end.
                    let c = old.px[first + x - *down as usize * w];
                    let near = above + edge;
                    if *down > 0 && near > 0 { lerp(c, glow, (near * 120 / edge) as u32) } else { c }
                } else {
                    // In its shadow.
                    lit(new.px[first + x], -(110 - above * 110 / (3 * edge)).max(0))
                };
            }
        });
    }

    /// The signal is lost, and another one found.
    fn glitch(&self, t: f32, (old, new): (Look, Look), out: &mut [u32]) {
        let (step, wild) = ((t * 21.0) as i32, (t * PI).sin());
        let (w, h) = (self.w as i32, self.h as i32);
        let line = (h / 34).max(1);
        let split = (self.one * 0.022 * wild * (0.4 + lot(step, 5, self.seed))) as i32;
        self.rows(out, |y, row| {
            let y = y as i32;
            // Bands of more than one height at once.
            let (thin, broad) = (y / line, y / (line * 5));
            let pick = |k: i32, n: i32| lot(k, n * 100 + step, self.seed);
            let torn = if pick(thin, 1) < 0.35 * wild { pick(thin, 2) - 0.5 } else { 0.0 } + if pick(broad, 3) < 0.45 * wild { (pick(broad, 4) - 0.5) * 0.7 } else { 0.0 };
            let shift = (torn * w as f32 * 0.32 * wild) as i32;
            // Each band is through at a time of its own, and flickers before.
            let when = 0.18 + 0.64 * (0.6 * lot(broad, 71, self.seed) + 0.4 * lot(thin, 72, self.seed));
            let there = t >= when || (t > when - 0.16 && pick(thin, 6) < 0.4);
            let from = &(if there { new } else { old }).px[(y * w) as usize..((y + 1) * w) as usize];
            let dark = if y / (h / 270).max(1) % 3 == 0 { -(70.0 * wild) as i32 } else { 0 };
            let bright = if pick(thin, 7) < 0.05 * wild { 36 } else { 0 };
            let at = |x: i32| from[x.rem_euclid(w) as usize];
            for (x, to) in row.iter_mut().enumerate() {
                let x = x as i32 + shift;
                let c = at(x + split) & 0x00FF_0000 | at(x) & 0x0000_FF00 | at(x - split) & 0xFF | 0xFF00_0000;
                *to = lit(c, dark + bright);
            }
        });
    }

    /// A page is turned: the old one rolls up from its lower right corner, and
    /// its back is seen.
    fn page(&self, t: f32, (old, new): (Look, Look), out: &mut [u32]) {
        let (w, h) = (self.w as f32, self.h as f32);
        let lean = 0.42 * (1.0 - 0.6 * t);
        let (ny, nx) = lean.sin_cos();
        let end = w * nx + h * ny;
        let round = self.one * (0.10 + 0.05 * (t * PI).sin());
        // Where it leaves the ground: from beyond the corner to beyond the other.
        let fold = end + round * 0.1 - t * (end + round * 3.0);
        let set_out = ease(0.0, 0.05, t) * (1.0 - ease(0.9, 1.0, t));
        self.rows(out, |y, row| {
            let first = (y * self.w) as usize;
            let fy = y as f32 + 0.5;
            for (x, to) in row.iter_mut().enumerate() {
                let fx = x as f32 + 0.5;
                let u = fx * nx + fy * ny;
                let past = u - fold;
                let from = |s: f32| (fx + (fold + s - u) * nx, fy + (fold + s - u) * ny);
                if past < round {
                    // The back, over all else: rolled, and flat behind that.
                    let up = if past > 0.0 { PI - (past / round).asin() } else { PI };
                    let (sx, sy) = from(up * round - past.min(0.0));
                    if old.has(sx, sy) {
                        let shade = if past > 0.0 { -(150.0 * (past / round).powi(2)) as i32 } else { -(30.0 * (past / round).exp()) as i32 };
                        *to = lit(lerp(old.at(sx, sy), 0xFFE4_E0D8, 128), shade);
                        continue;
                    }
                    if past <= 0.0 {
                        // (In the shadow of what is rolled up over it.)
                        *to = lit(old.px[first + x], -(70.0 * set_out * (past / round * 1.6).exp()) as i32);
                        continue;
                    }
                    let (sx, sy) = from((past / round).asin() * round);
                    if old.has(sx, sy) {
                        *to = lit(old.at(sx, sy), -(120.0 * past / round) as i32);
                        continue;
                    }
                }
                *to = lit(new.px[first + x], -(150.0 * set_out * (-(past - round).max(0.0) / (round * 1.4)).exp()) as i32);
            }
        });
    }

    /// How the picture breaks: as glass does, along lines from where it was
    /// hit and others around that.
    fn broken(&self) -> Vec<Shard> {
        const ROUND: i32 = 15;
        const RINGS: i32 = 8;
        let (ox, oy) = self.from;
        let node = |ring: i32, k: i32| -> P {
            let k = k.rem_euclid(ROUND);
            let turn = (k as f32 + 0.62 * (lot(k, 1, self.seed) - 0.5) + 0.3 * (lot(k, 10 + ring, self.seed) - 0.5)) / ROUND as f32 * TAU;
            let far = (ring as f32 + if (1..RINGS).contains(&ring) { 0.55 * (lot(k, 30 + ring, self.seed) - 0.5) } else { 0.0 }) / RINGS as f32;
            // (The last ones are well beyond the corners.)
            let far = self.all * 1.12 * far.powf(1.45);
            (ox + turn.cos() * far, oy + turn.sin() * far)
        };
        let mut shards = Vec::new();
        for (ring, k) in (0..RINGS).flat_map(|r| (0..ROUND).map(move |k| (r, k))) {
            let [a, b, c, d] = [node(ring, k), node(ring + 1, k), node(ring + 1, k + 1), node(ring, k + 1)];
            let halves = if ring == 0 { [Some([a, b, c]), None] } else if lot(k, 50 + ring, self.seed) < 0.5 { [Some([a, b, c]), Some([a, c, d])] } else { [Some([a, b, d]), Some([b, c, d])] };
            for (half, at) in halves.into_iter().enumerate().filter_map(|(n, h)| Some((n as i32, h?))) {
                let middle = (at.iter().map(|p| p.0).sum::<f32>() / 3.0, at.iter().map(|p| p.1).sum::<f32>() / 3.0);
                let (dx, dy) = (middle.0 - ox, middle.1 - oy);
                let far = dx.hypot(dy).max(1.0);
                let own = |n: i32| lot(ring * 64 + k * 2 + half, 80 + n, self.seed);
                let speed = (0.10 + 0.28 * own(0)) * (1.25 - 0.8 * far / self.all).max(0.2);
                shards.push(Shard {
                    at,
                    middle,
                    loose: 0.07 + 0.26 * (far / self.all) + 0.07 * own(1),
                    off: (dx / far * speed, dy / far * speed * 0.8 - 0.12 * own(2)),
                    turn: (own(3) - 0.5) * 3.4,
                    tumble: (own(4) - 0.5) * 9.0,
                    about: own(5) * PI,
                    near: 0.1 + 0.75 * own(6),
                });
            }
        }
        // (What comes nearer lies over the rest.)
        shards.sort_by(|a, b| a.near.total_cmp(&b.near));
        shards
    }

    /// Hit, it breaks, and the pieces fall off the new one.
    fn shatter(&self, t: f32, (old, new): (Look, Look), out: &mut [u32]) {
        let (w, h) = (self.w as f32, self.h as f32);
        struct Seen {
            at: [P; 3],
            /// From the screen back to the picture.
            back: [f32; 6],
            light: i32,
            /// How strongly its broken edge shines, and how far a point is
            /// within each side (`x * .0 + y * .1 + .2`).
            edge: f32,
            sides: [(f32, f32, f32); 3],
        }
        let crack = ease(0.0, 0.07, t);
        let seen: Vec<Seen> = self
            .shards
            .iter()
            .filter_map(|s| {
                let gone = ((t - s.loose) / (1.0 - s.loose)).clamp(0.0, 1.0);
                let (sin, cos) = (s.turn * gone).sin_cos();
                // Tumbling, it is seen more or less from its side.
                let (tumble, near) = ((s.tumble * gone).cos(), 1.0 + s.near * gone);
                let (asin, acos) = s.about.sin_cos();
                let thin = if tumble.abs() < 0.06 { 0.06f32.copysign(tumble) } else { tumble };
                // Squeezed across the line it tumbles about, then turned.
                let (a, b, d) = (acos * acos + thin * asin * asin, (1.0 - thin) * asin * acos, asin * asin + thin * acos * acos);
                let m = [(cos * a - sin * b) * near, (cos * b - sin * d) * near, (sin * a + cos * b) * near, (sin * b + cos * d) * near];
                let mid = (s.middle.0 + s.off.0 * gone * w, s.middle.1 + s.off.1 * gone * h + 2.3 * gone * gone * h);
                let to = |p: P| {
                    let (x, y) = (p.0 - s.middle.0, p.1 - s.middle.1);
                    (mid.0 + m[0] * x + m[1] * y, mid.1 + m[2] * x + m[3] * y)
                };
                let at = s.at.map(to);
                if at.iter().all(|p| p.1 >= h) || at.iter().all(|p| p.0 < 0.0) || at.iter().all(|p| p.0 >= w) {
                    return None;
                }
                let det = m[0] * m[3] - m[1] * m[2];
                let i = [m[3] / det, -m[1] / det, -m[2] / det, m[0] / det];
                let back = [i[0], i[1], s.middle.0 - i[0] * mid.0 - i[1] * mid.1, i[2], i[3], s.middle.1 - i[2] * mid.0 - i[3] * mid.1];
                let far = (s.middle.0 - self.from.0).hypot(s.middle.1 - self.from.1) / self.all;
                let light = if gone > 0.0 { ((s.tumble * gone).sin() * if s.tumble > 0.0 { 52.0 } else { 120.0 }) as i32 - (30.0 * gone) as i32 } else { 0 };
                // The cracks run out from where it was hit.
                let edge = ease(far - 0.1, far + 0.05, crack * 1.2 - 0.1) * (0.62 - 0.3 * gone);
                let sides = [0, 1, 2].map(|k| {
                    let (a, b, c) = (at[k], at[(k + 1) % 3], at[(k + 2) % 3]);
                    let (nx, ny) = (a.1 - b.1, b.0 - a.0);
                    let long = nx.hypot(ny).max(1e-3).copysign(nx * (c.0 - a.0) + ny * (c.1 - a.1));
                    (nx / long, ny / long, -(nx * a.0 + ny * a.1) / long)
                });
                Some(Seen { at, back, light, edge, sides })
            })
            .collect();
        let wide = (self.one / 700.0).max(0.8);
        let behind = -(120.0 * (1.0 - ease(0.1, 0.8, t))) as i32;
        self.rows(out, |y, row| {
            let first = (y * self.w) as usize;
            for (to, c) in row.iter_mut().zip(&new.px[first..]) {
                *to = lit(*c, behind);
            }
            let fy = y as f32 + 0.5;
            for s in &seen {
                let Some((l, r)) = across(&s.at, fy) else { continue };
                // (To whole pixels so that two beside each other leave none out.)
                let (x0, x1) = ((l - 0.5).ceil().max(0.0) as usize, ((r - 0.5).ceil().max(0.0) as usize).min(row.len()));
                if x0 >= x1 {
                    continue;
                }
                let m = &s.back;
                for (x, to) in row[x0..x1].iter_mut().enumerate() {
                    let fx = (x0 + x) as f32 + 0.5;
                    let (sx, sy) = (m[0] * fx + m[1] * fy + m[2], m[3] * fx + m[4] * fy + m[5]);
                    // (The glass is no larger than the screen was.)
                    if sx < -0.5 || sy < -0.5 || sx > old.w as f32 + 0.5 || sy > old.h as f32 + 0.5 {
                        continue;
                    }
                    let c = lit(old.at(sx, sy), s.light);
                    let within = s.sides.iter().fold(f32::MAX, |least, n| least.min(fx * n.0 + fy * n.1 + n.2));
                    let rim = (wide + 0.5 - within).clamp(0.0, 1.0) * s.edge;
                    *to = if rim > 0.0 { lerp(c, 0xFFE8_F2FF, part(rim)) } else { c };
                }
            }
        });
    }

    /// Lays pictures on their corners, by several threads, the first one
    /// furthest back.
    fn lay(&self, out: &mut [u32], cards: &[([P; 4], Paint)]) {
        let (w, h) = (self.w, self.h);
        let within = Within { from: (-4.0, -4.0), to: (w as f32 + 4.0, h as f32 + 4.0), soft: (1.0, 1.0) };
        let mut b = Buf::new(out, w, h, w);
        b.in_strips(u64::from(w) * u64::from(h), |b| cards.iter().for_each(|(at, paint)| fill_quad(b, *at, 0.0, paint, (0.0, [0; 4]), &within, None)));
    }

    /// Where a point about the middle of the screen, so far behind it, is seen.
    fn seen(&self, x: f32, y: f32, z: f32) -> P {
        let (w, h) = (self.w as f32, self.h as f32);
        let near = w * 1.3 / (w * 1.3 + z).max(w * 0.1);
        (w / 2.0 + x * near, h / 2.0 + y * near)
    }

    fn paint(&self, px: &Px, part: (P, P), dim: f32) -> Paint {
        Paint::Picture { px: px.clone(), sw: self.w, sh: self.h, part, dim, seen: (1.0, 1.0) }
    }

    /// Both are sides of a cube, which stands back as it turns, over a floor
    /// that shines.
    fn cube(&self, t: f32, (old, new): (&Px, &Px), out: &mut [u32]) {
        out.fill(DARK);
        let (w, h) = (self.w as f32, self.h as f32);
        let (turn, away) = (t * PI / 2.0, 0.55 * w * (t * PI).sin());
        let way = if lot(1, 1, self.seed) < 0.5 { 1.0 } else { -1.0 };
        let mut cards = Vec::new();
        for (px, turn) in [(old, -turn), (new, PI / 2.0 - turn)] {
            let (sin, cos) = turn.sin_cos();
            if cos <= 0.01 {
                continue;
            }
            // (Its sides are as far from its middle as half the screen is wide.)
            let at = |side: f32, y: f32| self.seen(way * w / 2.0 * (side * cos + sin), y, w / 2.0 * (1.0 - cos + side * sin) + away);
            let (l, r) = (-way, way);
            let dim = 0.75 * (1.0 - cos);
            let foot = h / 2.0;
            let floor = [at(l, foot + h * 0.3), at(r, foot + h * 0.3), at(r, foot), at(l, foot)];
            let mirrored = Paint::Picture { px: px.clone(), sw: self.w, sh: self.h, part: ((0.0, 0.7), (1.0, 1.0)), dim, seen: (0.0, 0.32) };
            cards.push((floor, mirrored));
            cards.push(([at(l, -foot), at(r, -foot), at(r, foot), at(l, foot)], self.paint(px, ((0.0, 0.0), (1.0, 1.0)), dim)));
        }
        self.lay(out, &cards);
    }

    /// The old one opens in its middle, away from you, and you go through to
    /// the new one.
    fn doors(&self, t: f32, (old, new): (&Px, &Px), out: &mut [u32]) {
        out.fill(DARK);
        let (x, y) = (self.w as f32 / 2.0, self.h as f32 / 2.0);
        // How far behind them it is, and how much of that way is gone.
        let (deep, gone) = (x * 1.15, ease(0.22, 1.0, t));
        let back = deep * (1.0 - gone);
        let whole = [self.seen(-x, -y, back), self.seen(x, -y, back), self.seen(x, y, back), self.seen(-x, y, back)];
        let mut cards = vec![(whole, self.paint(new, ((0.0, 0.0), (1.0, 1.0)), 0.75 * (1.0 - ease(0.0, 0.8, t))))];
        let (sin, cos) = (ease(0.0, 0.72, t) * PI * 0.5).sin_cos();
        for side in [-1.0f32, 1.0] {
            // Its hinge is at the screen's edge.
            let post = -deep * gone;
            let (free, far) = (side * (x - x * cos), post + x * sin);
            let (hinge, open) = ([self.seen(side * x, -y, post), self.seen(side * x, y, post)], [self.seen(free, -y, far), self.seen(free, y, far)]);
            let (at, part) = if side < 0.0 {
                ([hinge[0], open[0], open[1], hinge[1]], ((0.0, 0.0), (0.5, 1.0)))
            } else {
                ([open[0], hinge[0], hinge[1], open[1]], ((0.5, 0.0), (1.0, 1.0)))
            };
            if (at[1].0 - at[0].0) > 0.5 {
                cards.push((at, self.paint(old, part, 0.55 * sin)));
            }
        }
        self.lay(out, &cards);
    }

    /// Tiles turn over, one after the other, with the new one on their backs.
    fn flip(&self, t: f32, (old, new): (&Px, &Px), out: &mut [u32]) {
        // (Under them it is still dark.)
        let under = -(190.0 * (1.0 - ease(0.45, 1.0, t))) as i32;
        out.iter_mut().zip(&new[..]).for_each(|(to, c)| *to = lit(*c, under));
        let (w, h) = (self.w as f32, self.h as f32);
        let across = 14;
        let down = ((across as f32 * h / w).round() as i32).max(1);
        let (tw, th) = (w / across as f32, h / down as f32);
        let mut cards: Vec<(f32, [P; 4], Paint)> = Vec::new();
        for (cx, cy) in (0..down).flat_map(|y| (0..across).map(move |x| (x, y))) {
            let (x, y) = ((cx as f32 + 0.5) * tw, (cy as f32 + 0.5) * th);
            let wait = 0.88 * (x - self.from.0).hypot(y - self.from.1) / self.all + 0.12 * lot(cx, cy, self.seed);
            let gone = smooth((t * 2.5 - wait * 1.5).clamp(0.0, 1.0));
            let (sin, cos) = (gone * PI).sin_cos();
            if cos.abs() < 0.015 {
                continue;
            }
            // They rise as they turn.
            let eye = tw * 3.2;
            let at = |side: f32, up: f32| {
                let (px, pz) = (side * tw / 2.0 * cos.abs(), side * tw / 2.0 * sin * cos.signum() - tw * 0.75 * sin);
                let near = eye / (eye + pz);
                (x + px * near, y + up * th / 2.0 * near)
            };
            let (u, v) = (cx as f32 / across as f32, cy as f32 / down as f32);
            let part = ((u, v), (u + 1.0 / across as f32, v + 1.0 / down as f32));
            let paint = self.paint(if cos > 0.0 { old } else { new }, part, 0.38 * sin);
            cards.push((sin, [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)], paint));
        }
        cards.sort_by(|a, b| a.0.total_cmp(&b.0));
        let cards: Vec<_> = cards
            .into_iter()
            .map(|(up, at, paint)| {
                // (Those that lie leave no seam between them.)
                let [a, b, c, d] = at;
                let by = if up < 0.02 { 0.75 } else { 0.0 };
                ([(a.0 - by, a.1 - by), (b.0 + by, b.1 - by), (c.0 + by, c.1 + by), (d.0 - by, d.1 + by)], paint)
            })
            .collect();
        self.lay(out, &cards);
    }
}

/// From where to where a row at `y` is in a triangle.
fn across(at: &[P; 3], y: f32) -> Option<P> {
    let (mut l, mut r) = (f32::MAX, f32::MIN);
    for k in 0..3 {
        // (Always from the upper end, so that two that share a side agree.)
        let (a, b) = (at[k], at[(k + 1) % 3]);
        let (a, b) = if a.1 <= b.1 { (a, b) } else { (b, a) };
        if y >= a.1 && y < b.1 {
            let x = a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1));
            (l, r) = (l.min(x), r.max(x));
        }
    }
    (l < r).then_some((l, r))
}
