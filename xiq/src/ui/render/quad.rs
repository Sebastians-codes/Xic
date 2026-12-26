//! A picture or a colour laid on any four corners: a card that is turned or
//! tilted in space. The corners of a flat thing seen in perspective say all
//! there is to know about where its other points are.

use super::fb::Buf;

type P = (f32, f32);

/// What is on it.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Flat([u8; 4]),
    Picture {
        px: std::sync::Arc<Vec<u32>>,
        sw: u32,
        sh: u32,
        /// What of it is taken: from there to there, in shares of it.
        part: (P, P),
        /// How much darker (0 to 1).
        dim: f32,
        /// How much of it shows at its top and at its foot, and between them
        /// in proportion (a reflection sinks away).
        seen: (f32, f32),
    },
}

/// Where it shows: from the left top corner to the right bottom one, and over
/// how much of that, across and down, it comes out of nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Within {
    pub from: P,
    pub to: P,
    pub soft: P,
}

impl Within {
    /// How much there is of what is at `(x, y)`.
    pub fn seen(&self, x: f32, y: f32) -> f32 {
        let one = |v: f32, from: f32, to: f32, soft: f32| ((v - from).min(to - v) / soft.max(1.0)).clamp(0.0, 1.0);
        one(x, self.from.0, self.to.0, self.soft.0) * one(y, self.from.1, self.to.1, self.soft.1)
    }
}

/// From the screen to the card, whose corners are at 0 and 1 (row by row; the
/// third is what the first two are divided by).
struct Onto([[f32; 3]; 3]);

impl Onto {
    /// `at`: where the card's left top, right top, right bottom and left bottom
    /// are. `None` if it is seen from its edge.
    fn new(at: [P; 4]) -> Option<Self> {
        let [p0, p1, p2, p3] = at;
        let (d1, d2) = ((p1.0 - p2.0, p1.1 - p2.1), (p3.0 - p2.0, p3.1 - p2.1));
        let d3 = (p0.0 - p1.0 + p2.0 - p3.0, p0.1 - p1.1 + p2.1 - p3.1);
        let det = d1.0 * d2.1 - d2.0 * d1.1;
        if det.abs() < 1e-3 {
            return None;
        }
        let g = (d3.0 * d2.1 - d2.0 * d3.1) / det;
        let h = (d1.0 * d3.1 - d3.0 * d1.1) / det;
        // From the card to the screen...
        let (a, b, c) = (p1.0 - p0.0 + g * p1.0, p3.0 - p0.0 + h * p3.0, p0.0);
        let (d, e, f) = (p1.1 - p0.1 + g * p1.1, p3.1 - p0.1 + h * p3.1, p0.1);
        // ...and back (what all are divided by cancels out).
        let back = [[e - f * h, c * h - b, b * f - c * e], [f * g - d, a - c * g, c * d - a * f], [d * h - e * g, b * g - a * h, a * e - b * d]];
        // (What is before the eye is to be above 0 there.)
        let middle = (at.iter().map(|p| p.0).sum::<f32>() / 4.0, at.iter().map(|p| p.1).sum::<f32>() / 4.0);
        let by = back[2][0] * middle.0 + back[2][1] * middle.1 + back[2][2];
        Some(Self(if by < 0.0 { back.map(|row| row.map(|v| -v)) } else { back }))
    }
}

fn far(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn lerp(a: u32, b: u32, w: u32) -> u32 {
    let rb = ((a & 0x00ff_00ff) * (256 - w) + (b & 0x00ff_00ff) * w) >> 8 & 0x00ff_00ff;
    let ag = (((a >> 8) & 0x00ff_00ff) * (256 - w) + ((b >> 8) & 0x00ff_00ff) * w) & 0xff00_ff00;
    rb | ag
}

/// Where along a row, whose pixels are at `x`, `(a * x + b) / (c * x + d)` is
/// from `lo` to `hi`, before the eye (where what it is divided by is above 0).
/// It only rises or only falls there, so that is one stretch.
fn stretch((a, b): P, (c, d): P, lo: f32, hi: f32) -> P {
    const NONE: P = (0.0, -1.0);
    // From where on `k * x + n` is above 0, or up to where.
    let above = |k: f32, n: f32| match -n / k {
        _ if k.abs() < 1e-9 => if n > 0.0 { (f32::MIN, f32::MAX) } else { NONE },
        x if k > 0.0 => (x, f32::MAX),
        x => (f32::MIN, x),
    };
    let ends = [above(c, d), above(a - lo * c, b - lo * d), above(hi * c - a, hi * d - b)];
    ends.iter().fold((f32::MIN, f32::MAX), |all, s| if s.1 < s.0 { NONE } else { (all.0.max(s.0), all.1.min(s.1)) })
}

/// So many pixels are gone along between two places that are worked out.
const STEP: u32 = 16;

/// Where a rounded card lies: the way onto it, and how large it is seen, which
/// is what its rim and corners go by.
struct Lie {
    onto: Onto,
    w: f32,
    h: f32,
    r: f32,
}

impl Lie {
    fn new(at: [P; 4], radius: f32) -> Option<Self> {
        let w = (far(at[0], at[1]) + far(at[3], at[2])) / 2.0;
        let h = (far(at[0], at[3]) + far(at[1], at[2])) / 2.0;
        Some(Self { onto: Onto::new(at)?, w, h, r: radius.min(w / 2.0).min(h / 2.0) })
    }

    /// Where row `y` is on it at all.
    fn on(&self, y: u32) -> P {
        let (u, v, by) = self.row(y);
        both(stretch(u, by, -1.5 / self.w, 1.0 + 1.5 / self.w), stretch(v, by, -1.5 / self.h, 1.0 + 1.5 / self.h))
    }

    /// Where row `y` is well inside it: clear of its round corners and of a
    /// rim so wide.
    fn inside(&self, y: u32, rim: f32) -> P {
        let (u, v, by) = self.row(y);
        // Of some straight cards that lie within the round one, the longest.
        let mut best = (0.0, -1.0);
        for (across, down) in [(1.0, 0.0), (0.92, 0.38), (0.707, 0.707), (0.38, 0.92), (0.0, 1.0f32)] {
            let from = |part: f32, all: f32| (self.r * (1.0 - part) + (rim + 1.0) * part.max(0.3)).max(rim + 1.0) / all;
            let (iu, iv) = (from(across, self.w), from(down, self.h));
            if iu < 0.5 && iv < 0.5 {
                let wide = stretch(u, by, iu, 1.0 - iu);
                let is = both(wide, stretch(v, by, iv, 1.0 - iv));
                best = if is.1 - is.0 > best.1 - best.0 { is } else { best };
                if across == 1.0 && is == wide {
                    // From side to side: most rows are, and none has more.
                    return best;
                }
            }
        }
        best
    }

    fn row(&self, y: u32) -> (P, P, P) {
        let row = self.onto.0.map(|c| (c[0], c[1] * (y as f32 + 0.5) + c[2]));
        (row[0], row[1], row[2])
    }
}

fn both(a: P, b: P) -> P {
    (a.0.max(b.0), a.1.min(b.1))
}

/// A card that will lie over another one and hides what it covers: that need
/// not be drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over {
    pub at: [P; 4],
    pub radius: f32,
}

/// Draws `paint` on the corners `at`, rounded by `radius` and with a rim so
/// wide in that colour along its inside, where that shows and isn't hidden by
/// what will lie `over` it.
#[allow(clippy::too_many_arguments)]
pub fn fill_quad(b: &mut Buf, at: [P; 4], radius: f32, paint: &Paint, rim: (f32, [u8; 4]), within: &Within, over: Option<&Over>) {
    fill(b, at, radius, paint, rim, within, over, true);
}

/// That, and whether its middle is gone through `quick`ly.
#[allow(clippy::too_many_arguments)]
fn fill(b: &mut Buf, at: [P; 4], radius: f32, paint: &Paint, (rim, rim_color): (f32, [u8; 4]), within: &Within, over: Option<&Over>, quick: bool) {
    let Some(lie) = Lie::new(at, radius) else { return };
    let (Onto(m), w, h, r) = (&lie.onto, lie.w, lie.h, lie.r);
    let over = over.and_then(|o| Lie::new(o.at, o.radius));
    let ends = |of: fn(&P) -> f32| at.iter().map(of).fold((f32::MAX, f32::MIN), |(l, m), v| (l.min(v), m.max(v)));
    let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
    let (from, to) = (within.from, within.to);
    let (x0, y0) = ((x0 - 1.0).max(from.0).max(b.x0 as f32) as u32, (y0 - 1.0).max(from.1).max(b.y0 as f32) as u32);
    let (x1, y1) = (((x1 + 2.0).min(to.0).max(0.0) as u32).min(b.w), ((y1 + 2.0).min(to.1).max(0.0) as u32).min(b.h));
    let rim_color = flat(rim_color);
    let one = |x: u32, y: u32, row: &[f32; 3]| -> Option<(u32, f32)> {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let by = (m[2][0] * fx + row[2]).max(1e-9);
        let (cu, cv) = ((m[0][0] * fx + row[0]) / by, (m[1][0] * fx + row[1]) / by);
        // How far it is outside of the rounded card.
        let (dx, dy) = ((cu - 0.5).abs() * w - w / 2.0 + r, (cv - 0.5).abs() * h - h / 2.0 + r);
        let out = dx.max(dy).min(0.0) + dx.max(0.0).hypot(dy.max(0.0)) - r;
        let cover = (0.5 - out).min(1.0);
        if cover <= 0.0 {
            return None;
        }
        let cover = cover * within.seen(fx, fy);
        let (color, seen) = match paint {
            Paint::Flat(c) => (flat(*c), 1.0),
            Paint::Picture { px, sw, sh, part: (a, b), dim, seen } => {
                let (u, v) = (a.0 + (b.0 - a.0) * cu, a.1 + (b.1 - a.1) * cv);
                (dimmed(sample(px, *sw, *sh, u, v), *dim), (seen.0 + (seen.1 - seen.0) * cv).clamp(0.0, 1.0))
            }
        };
        let on_rim = if rim > 0.0 { (out + rim + 0.5).clamp(0.0, 1.0) } else { 0.0 };
        let color = if on_rim > 0.0 { lerp(color, rim_color, (on_rim * 256.0) as u32) } else { color };
        Some((color, cover * seen))
    };
    // In its middle there is no rim to see to: that is gone through quickly.
    let quick = quick && match paint {
        Paint::Flat(_) => true,
        Paint::Picture { px, sw, sh, .. } => px.len() >= (*sw * *sh) as usize && *sw > 1 && *sh > 1,
    };
    // (Of a frame there is only the rim.)
    let nothing = matches!(paint, Paint::Flat([_, _, _, 0]));
    let clear = (from.0 + within.soft.0.max(1.0), to.0 - within.soft.0.max(1.0));
    for y in y0..y1 {
        let (u, v, by) = lie.row(y);
        let row = [u.1, v.1, by.1];
        // (To whole pixels: all that it touches, or only those all inside.)
        let (on, shows) = (lie.on(y), within.seen((from.0 + to.0) / 2.0, y as f32 + 0.5) >= 1.0);
        let (l, e) = ((on.0 - 1.5).max(x0 as f32) as u32, ((on.1 + 1.5).max(0.0) as u32).min(x1));
        let whole = |s: P, (l, e): (u32, u32)| {
            let (il, ie) = ((s.0.max(0.0).ceil() as u32).max(l), (s.1.max(0.0) as u32).min(e));
            if ie > il { (il, ie) } else { (e, e) }
        };
        let hidden = match &over {
            Some(o) if shows => whole(both(o.inside(y, 0.0), clear), (l, e)),
            _ => (e, e),
        };
        for (l, e) in [(l, hidden.0), (hidden.1, e)] {
            if l >= e {
                continue;
            }
            let inside = if quick { whole(lie.inside(y, rim), (l, e)) } else { (e, e) };
            for x in (l..inside.0).chain(inside.1..e) {
                if let Some((color, cover)) = one(x, y, &row) {
                    b.blend_cov(x, y, color, (cover * 255.0) as u8);
                }
            }
            if nothing {
                continue;
            }
            let first = b.row(y);
            let to = &mut b.px[first + inside.0 as usize..first + inside.1 as usize];
            // How much of it shows at a pixel, and where on the picture that is.
            let place = |x: u32| {
                let fx = x as f32 + 0.5;
                let by = by.0 * fx + by.1;
                let (cu, cv) = ((u.0 * fx + u.1) / by, (v.0 * fx + v.1) / by);
                let one = |a: f32, b: f32, t: f32, n: u32| (((a + (b - a) * t) * n as f32 - 0.5) * 65536.0) as i32;
                let (seen, sx, sy) = match paint {
                    Paint::Flat(_) => (1.0, 0, 0),
                    Paint::Picture { sw, sh, part: (p, q), seen, .. } => ((seen.0 + (seen.1 - seen.0) * cv).clamp(0.0, 1.0), one(p.0, q.0, cu, *sw), one(p.1, q.1, cv, *sh)),
                };
                ((seen * within.seen(fx, y as f32 + 0.5) * 65536.0) as i32, sx, sy)
            };
            let mut was = place(inside.0);
            for (k, some) in to.chunks_mut(STEP as usize).enumerate() {
                // (Between two such places it is as good as straight.)
                let next = place(inside.0 + (k as u32 + 1) * STEP);
                let step = |a: i32, b: i32| (b - a) / STEP as i32;
                let (da, dx, dy) = (step(was.0, next.0), step(was.1, next.1), step(was.2, next.2));
                let (mut a, mut sx, mut sy) = was;
                let all = was.0 >= 65536 && next.0 >= 65536;
                was = next;
                if !all && a <= 0 && next.0 <= 0 {
                    continue;
                }
                match paint {
                    Paint::Flat(c) if all && c[3] == 255 => some.fill(flat(*c)),
                    Paint::Flat(c) => {
                        let c = flat(*c);
                        for to in some {
                            *to = laid(*to, c, (a >> 8) as u32);
                            a += da;
                        }
                    }
                    Paint::Picture { px, sw, sh, dim, .. } => {
                        let keep = ((1.0 - dim.clamp(0.0, 1.0)) * 256.0) as u32;
                        let (most_x, most_y) = ((*sw as i32 - 1) << 16, (*sh as i32 - 1) << 16);
                        for to in some {
                            let (x, y) = (sx.clamp(0, most_x - 1) as usize, sy.clamp(0, most_y - 1) as usize);
                            let i = (y >> 16) * *sw as usize + (x >> 16);
                            let (wx, wy) = ((x >> 8 & 0xFF) as u32, (y >> 8 & 0xFF) as u32);
                            let (up, low) = (&px[i..i + 2], &px[i + *sw as usize..i + *sw as usize + 2]);
                            let c = lerp(lerp(up[0], up[1], wx), lerp(low[0], low[1], wx), wy);
                            // (A wallpaper hides all that is behind it.)
                            let c = 0xFF00_0000 | if keep < 256 { darker(c, keep) } else { c };
                            *to = if all { c } else { laid(*to, c, (a >> 8) as u32) };
                            (a, sx, sy) = (a + da, sx + dx, sy + dy);
                        }
                    }
                }
            }
        }
    }
}

/// `c` laid on `to`, so much of it (up to 256).
fn laid(to: u32, c: u32, part: u32) -> u32 {
    let part = part.min(256);
    let keep = 256 - ((c >> 24) + (c >> 31)) * part / 256;
    let each = |shift: u32| ((to >> shift & 0xFF) * keep + (c >> shift & 0xFF) * part + 128) >> 8;
    each(24).min(255) << 24 | each(16).min(255) << 16 | each(8).min(255) << 8 | each(0).min(255)
}

fn flat([r, g, b, a]: [u8; 4]) -> u32 {
    let part = |c: u8| c as u32 * a as u32 / 255;
    (a as u32) << 24 | part(r) << 16 | part(g) << 8 | part(b)
}

fn darker(c: u32, keep: u32) -> u32 {
    (((c & 0x00ff_00ff) * keep) >> 8 & 0x00ff_00ff) | (((c >> 8 & 0xff) * keep) >> 8) << 8
}

/// `px` at a place on it, between its four pixels there.
fn sample(px: &[u32], sw: u32, sh: u32, u: f32, v: f32) -> u32 {
    let near = |t: f32, n: u32| {
        let t = (t * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        (t as u32, (t as u32 + 1).min(n - 1), (t.fract() * 256.0) as u32)
    };
    let ((x0, x1, wx), (y0, y1, wy)) = (near(u, sw), near(v, sh));
    let at = |x: u32, y: u32| px.get((y * sw + x) as usize).copied().unwrap_or(0);
    lerp(lerp(at(x0, y0), at(x1, y0), wx), lerp(at(x0, y1), at(x1, y1), wx), wy)
}

fn dimmed(c: u32, by: f32) -> u32 {
    if by <= 0.0 { c } else { c & 0xff00_0000 | darker(c, ((1.0 - by.min(1.0)) * 256.0) as u32) }
}

/// `px` at half its size: a card far off is drawn from that, so that its
/// picture is smooth as it moves.
pub fn halved(px: &[u32], sw: u32, sh: u32) -> Vec<u32> {
    let at = |x: u32, y: u32| px.get((y * sw + x) as usize).copied().unwrap_or(0);
    let each = (0..sh / 2).flat_map(|y| (0..sw / 2).map(move |x| (2 * x, 2 * y)));
    each.map(|(x, y)| lerp(lerp(at(x, y), at(x + 1, y), 128), lerp(at(x, y + 1), at(x + 1, y + 1), 128), 128)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render::fb::Framebuf;

    const ALL: Within = Within { from: (-9.0, -9.0), to: (999.0, 999.0), soft: (1.0, 1.0) };

    const NONE: (f32, [u8; 4]) = (0.0, [0; 4]);

    /// The quick way through the middle and the careful one come to the same.
    #[test]
    fn its_middle_is_as_what_is_around_it() {
        let px: Vec<u32> = (0..64 * 36).map(|i| 0xFF00_0000 | (i % 64 * 4) << 16 | (i / 64 * 7) << 8 | 0x40).collect();
        let picture = |seen| Paint::Picture { px: std::sync::Arc::new(px.clone()), sw: 64, sh: 36, part: ((0.1, 0.0), (0.9, 1.0)), dim: 0.3, seen };
        let soft = Within { from: (10.0, 0.0), to: (190.0, 100.0), soft: (40.0, 1.0) };
        let kinds = [(picture((1.0, 1.0)), ALL), (picture((1.0, 0.2)), ALL), (picture((1.0, 1.0)), soft), (Paint::Flat([200, 90, 30, 255]), ALL), (Paint::Flat([200, 90, 30, 120]), soft)];
        let shapes = [
            [(20.0, 10.0), (180.0, 10.0), (180.0, 90.0), (20.0, 90.0)],
            [(20.0, 5.0), (120.0, 30.0), (120.0, 70.0), (20.0, 95.0)],
            [(60.0, 4.0), (190.0, 40.0), (150.0, 97.0), (12.0, 60.0)],
            [(180.0, 10.0), (20.0, 20.0), (20.0, 80.0), (180.0, 90.0)],
            [(-60.0, -40.0), (260.0, -20.0), (240.0, 140.0), (-30.0, 150.0)],
        ];
        let rounded = shapes.iter().flat_map(|at| [12.0, 40.0].map(|r| (*at, r)));
        for ((at, radius), (paint, within)) in rounded.flat_map(|at| kinds.iter().map(move |k| (at, k))) {
            let draw = |quick| {
                let mut fb = Framebuf::new(200, 100);
                fb.view().fill(0xFF20_3040);
                fill(&mut fb.view(), at, radius, paint, (2.0, [255; 4]), within, None, quick);
                fb
            };
            let (quick, careful) = (draw(true), draw(false));
            let mut drawn = 0;
            for (x, y) in (0..100).flat_map(|y| (0..200).map(move |x| (x, y))) {
                let (a, b) = (quick.pixel(x, y), careful.pixel(x, y));
                for k in [0, 8, 16, 24] {
                    let far = (a >> k & 0xFF).abs_diff(b >> k & 0xFF);
                    // (Where a fade begins it does so a little rounder.)
                    assert!(far <= 14, "{at:?} {within:?} at {x} {y}: {a:x} {b:x}");
                }
                drawn += u32::from(a != 0xFF20_3040);
            }
            assert!(drawn > 3000, "{at:?}");
        }
    }

    /// What is left out under another card is nothing that is seen.
    #[test]
    fn what_another_card_hides_is_not_drawn_and_not_missed() {
        let (under, over) = ([(20.0, 5.0), (150.0, 20.0), (150.0, 80.0), (20.0, 95.0)], [(60.0, 12.0), (190.0, 2.0), (195.0, 96.0), (55.0, 88.0)]);
        let draw = |hidden: Option<&Over>, both: bool| {
            let mut fb = Framebuf::new(200, 100);
            fill_quad(&mut fb.view(), under, 9.0, &picture((1.0, 1.0)), (2.0, [255; 4]), &ALL, hidden);
            if both {
                fill_quad(&mut fb.view(), over, 9.0, &Paint::Flat([9, 9, 200, 255]), NONE, &ALL, None);
            }
            fb
        };
        let hides = Over { at: over, radius: 9.0 };
        let (all, less) = (draw(None, true), draw(Some(&hides), true));
        assert!((0..100).all(|y| (0..200).all(|x| all.pixel(x, y) == less.pixel(x, y))));
        assert_eq!((draw(None, false).pixel(100, 50) >> 24, draw(Some(&hides), false).pixel(100, 50)), (255, 0));
    }

    #[test]
    fn a_rim_runs_along_its_inside() {
        let at = [(20.0, 10.0), (100.0, 10.0), (100.0, 50.0), (20.0, 50.0)];
        let mut fb = Framebuf::new(200, 100);
        fill_quad(&mut fb.view(), at, 6.0, &picture((1.0, 1.0)), (3.0, [0, 0, 255, 255]), &ALL, None);
        for (x, y, is) in [(21, 30, 0xFF00_00FF), (98, 30, 0xFF00_00FF), (60, 11, 0xFF00_00FF), (60, 48, 0xFF00_00FF), (30, 30, 0xFFFF_0000), (19, 30, 0), (60, 51, 0)] {
            assert_eq!(fb.pixel(x, y), is, "{x} {y}");
        }
    }

    /// Left half red, right half green, 8 by 4.
    fn picture(seen: (f32, f32)) -> Paint {
        let px = (0..32).map(|i| if i % 8 < 4 { 0xFFFF_0000 } else { 0xFF00_FF00 }).collect();
        Paint::Picture { px: std::sync::Arc::new(px), sw: 8, sh: 4, part: ((0.0, 0.0), (1.0, 1.0)), dim: 0.0, seen }
    }

    fn drawn(at: [P; 4], radius: f32, paint: &Paint) -> Framebuf {
        let mut fb = Framebuf::new(200, 100);
        fill_quad(&mut fb.view(), at, radius, paint, NONE, &ALL, None);
        fb
    }

    #[test]
    fn it_comes_out_of_nothing_at_the_ends_of_where_it_shows() {
        let mut fb = Framebuf::new(200, 100);
        let within = Within { from: (40.0, 0.0), to: (160.0, 80.0), soft: (40.0, 1.0) };
        fill_quad(&mut fb.view(), [(0.0, 10.0), (200.0, 10.0), (200.0, 90.0), (0.0, 90.0)], 0.0, &Paint::Flat([255; 4]), NONE, &within, None);
        let alpha = |x, y| fb.pixel(x, y) >> 24;
        assert_eq!([alpha(20, 50), alpha(39, 50), alpha(161, 50), alpha(100, 85)], [0; 4]);
        assert!((120..136).contains(&alpha(60, 50)) && alpha(100, 50) == 255 && alpha(100, 78) == 255);
    }

    /// A picture's middle, as high as it is wide.
    #[test]
    fn a_part_of_a_picture_is_its_middle() {
        let Paint::Picture { px, sw, sh, dim, seen, .. } = picture((1.0, 1.0)) else { unreachable!() };
        let mut px = px.to_vec();
        (0..4).for_each(|y| (px[y * 8], px[y * 8 + 7]) = (0xFFFF_FFFF, 0xFFFF_FFFF));
        let paint = Paint::Picture { px: std::sync::Arc::new(px), sw, sh, part: ((0.25, 0.0), (0.75, 1.0)), dim, seen };
        let fb = drawn([(20.0, 10.0), (60.0, 10.0), (60.0, 50.0), (20.0, 50.0)], 0.0, &paint);
        assert_eq!((fb.pixel(21, 30), fb.pixel(58, 30)), (0xFFFF_0000, 0xFF00_FF00));
    }

    #[test]
    fn a_picture_square_on_is_where_it_is_said_to_be() {
        let fb = drawn([(20.0, 10.0), (100.0, 10.0), (100.0, 50.0), (20.0, 50.0)], 0.0, &picture((1.0, 1.0)));
        for (x, y, is) in [(20, 10, 0xFFFF_0000), (50, 30, 0xFFFF_0000), (70, 30, 0xFF00_FF00), (99, 49, 0xFF00_FF00), (19, 30, 0), (100, 30, 0), (50, 9, 0), (50, 50, 0)] {
            assert_eq!(fb.pixel(x, y), is, "{x} {y}");
        }
    }

    /// The near half of a card turned away takes more of what is seen of it.
    #[test]
    fn a_turned_card_is_drawn_in_perspective() {
        let at = [(20.0, 5.0), (120.0, 30.0), (120.0, 70.0), (20.0, 95.0)];
        let fb = drawn(at, 0.0, &picture((1.0, 1.0)));
        let middle = (20..120).find(|&x| fb.pixel(x, 50) & 0xFF00 > 0x8000).unwrap();
        assert!((82..=92).contains(&middle), "{middle}: not 70, halfway");
        assert_eq!((fb.pixel(30, 5), fb.pixel(118, 20)), (0, 0), "outside its slanted top");
    }

    #[test]
    fn it_is_rounded_and_sinks_away() {
        let at = [(20.0, 10.0), (180.0, 10.0), (180.0, 90.0), (20.0, 90.0)];
        let fb = drawn(at, 20.0, &picture((1.0, 0.0)));
        assert_eq!((fb.pixel(21, 11), fb.pixel(178, 11)), (0, 0), "no corners");
        let alpha = |y| fb.pixel(100, y) >> 24;
        assert!(alpha(12) > 240 && (110..145).contains(&alpha(50)) && alpha(88) < 15);
    }

    #[test]
    fn rejects_a_card_seen_from_its_edge_and_one_off_the_screen() {
        for at in [[(50.0, 10.0), (50.0, 10.0), (50.0, 60.0), (50.0, 60.0)], [(-90.0, -90.0), (-10.0, -90.0), (-10.0, -20.0), (-90.0, -20.0)], [(900.0, 0.0), (950.0, 0.0), (950.0, 40.0), (900.0, 40.0)]] {
            let fb = drawn(at, 8.0, &picture((1.0, 1.0)));
            assert!((0..100).all(|y| (0..200).all(|x| fb.pixel(x, y) == 0)));
        }
    }

    #[test]
    fn half_the_size_is_the_mean_of_four() {
        assert_eq!(halved(&[0xFF00_0000, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFF00_0000], 2, 2), [0xFF7F_7F7F]);
        assert_eq!(halved(&[0xFF11_2233; 32], 8, 4), [0xFF11_2233; 8]);
    }
}
