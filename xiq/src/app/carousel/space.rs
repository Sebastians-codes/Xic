//! The large looks of the picker: a tunnel, a galaxy, a globe, a wall around
//! you, a spiral and a billboard. As in `cards`, all of it follows from the
//! sprung selection. Pure.

use super::cards::{faded, picture, ring, smooth, square, Card, Pose, BARE, P, WIDE};
use super::*;
use crate::ui::render::quad::{Paint, Within};
use std::f32::consts::{PI, TAU};

/// Whether it is one of those: they take more room than the others, and the
/// chosen picture is shown larger than a thumbnail is.
pub(super) fn large(look: Walls) -> bool {
    matches!(look, Walls::Tunnel | Walls::Galaxy | Walls::Globe | Walls::Wall | Walls::Spiral | Walls::Billboard)
}

/// How wide the picker is with such a look, on a screen `sw` wide.
pub(super) fn wide(look: Walls, sw: u32) -> u32 {
    let (part, most) = match look {
        Walls::Globe => (0.60, 1300.0),
        Walls::Billboard => (0.68, 1500.0),
        Walls::Spiral => (0.74, 1600.0),
        _ => (0.88, 2100.0),
    };
    (sw as f32 * part).min(most) as u32
}

/// How far a card can be from the chosen one and still be seen.
pub(super) fn reach(look: Walls) -> f32 {
    match look {
        Walls::Tunnel => 18.0,
        Walls::Galaxy => 19.0,
        _ => 7.5,
    }
}

/// How the card `d` places after the chosen one is seen in an area `aw` by
/// `ah`, in those of them that are one row of cards; `i` is its number.
pub(super) fn pose(look: Walls, d: f32, (aw, ah): P, i: u32) -> Option<Pose> {
    let far = d.abs();
    let out = smooth(0.0, 1.0, far);
    match look {
        Walls::Tunnel => {
            // They hang on its wall, all around; the next one swings into the
            // middle, the last one flies past you.
            let (sin, cos) = (i as f32 * 2.4 - d * 0.07).sin_cos();
            let h = ah * (0.33 + 0.18 * (1.0 - out));
            let card = Card { yaw: -cos * 0.85 * out, pitch: -sin * 0.75 * out, x: aw * 0.52 * cos * out, y: ah * 0.66 * sin * out, z: ah * 0.19 * d, ..Card::flat(h * WIDE, h) };
            let there = if d < 0.0 { 1.0 - smooth(1.5, 3.2, far) } else { 1.0 - smooth(13.0, 18.0, far) };
            (d > -3.2).then(|| Pose { dim: 0.12 * out + 0.6 * smooth(0.0, 17.0, d), there, ..card.pose(ah * 1.5) })
        }
        Walls::Galaxy => {
            // On the two arms of a disc that lies before you: as it turns they
            // run in along the one and out along the other.
            let along = 0.21 * out + 0.27 * ((far - 1.0).max(0.0) / 18.0).powf(0.75);
            let (sin, cos) = (far.powf(0.72) * 1.05 + if d < 0.0 { PI } else { 0.0 } + 0.35).sin_cos();
            let h = ah * (0.48 - (0.27 + 0.0045 * far) * out);
            let lie = (i.wrapping_mul(2_654_435_761) >> 20) as f32 / 4096.0 - 0.5;
            let card = Card { yaw: 0.45 * cos * out, roll: lie * 0.22 * out, x: aw * along * cos, y: ah * 0.86 * along * sin, z: -aw * along * 0.62 * sin, ..Card::flat(h * WIDE, h) };
            let back = out * (20.0 - along * sin * 10.0);
            Some(Pose { back, dim: 0.10 * out + 0.42 * smooth(0.5, 18.0, far), there: 1.0 - smooth(14.0, 19.0, far), ..card.pose(ah * 2.6) })
        }
        _ => {
            // Around an upright line and up it, as stairs are; those behind it
            // are seen from behind.
            let (turn, h) = (d * TAU / 10.0, ah * (0.33 + 0.15 * (1.0 - out)));
            let round = (aw * 0.40).min(ah * 1.25);
            let card = Card { yaw: turn, x: round * turn.sin(), y: d * ah * 0.13, z: round * (1.0 - turn.cos()), ..Card::flat(h * WIDE, h) };
            Some(Pose { dim: 0.12 * out + 0.5 * smooth(0.0, 2.0 * round, card.z), there: 1.0 - smooth(5.0, 7.5, far), ..card.pose(ah * 2.3) })
        }
    }
}

/// The tunnel itself: frames of light that come towards you as you go, `p`
/// being how far you are.
pub(super) fn frames(p: f32, came: f32, area: Rect, within: Within, items: &mut Vec<Item>) {
    let (aw, ah) = (area.w as f32, area.h as f32);
    let (cx, cy) = (area.x as f32 + aw / 2.0, area.y as f32 + ah / 2.0);
    // One for every so many cards, the furthest first.
    const EACH: f32 = 2.0;
    let first = (p / EACH).floor();
    for k in (-1..10).rev() {
        let d = (first + k as f32) * EACH - p;
        let near = 1.5 / (1.5 + 0.19 * d);
        let there = came * smooth(20.0, 6.0, d) * smooth(-3.0, 1.0, d) * 0.34;
        if there <= 0.01 {
            continue;
        }
        let (w, h) = (aw * 1.02 * near, ah * 1.12 * near);
        let at = square(cx - w / 2.0, cy - h / 2.0, w, h);
        items.push(Item::Quad { at, radius: 46.0 * near, paint: Paint::Flat([0; 4]), rim: (3.0 * near, faded(N::accent(), there)), within, over: None });
    }
}

/// The wallpapers on lines, one below the other: on the globe, and on the wall
/// around you.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lines {
    across: usize,
    lines: usize,
    n: usize,
}

/// From one to the next on the globe, around it and up it, in radians.
const ROUND: f32 = 0.70;
const UP: f32 = 0.41;

impl Lines {
    /// `None` for a look that has none.
    pub fn new(look: Walls, n: usize) -> Option<Self> {
        let lines = match look {
            Walls::Globe if n > 24 => 5,
            Walls::Globe | Walls::Wall if n > 5 => 3,
            Walls::Globe | Walls::Wall => 1,
            _ => return None,
        };
        Some(Self { across: n.div_ceil(lines).max(1), lines, n })
    }

    /// Where one is: how many along its line, and which line that is.
    pub fn place(&self, i: usize) -> P {
        ((i % self.across) as f32, (i / self.across) as f32)
    }

    /// The one `lines` below `i`; the nearest there is.
    pub fn below(&self, i: usize, lines: i32) -> usize {
        let last = (self.n.max(1) - 1) / self.across;
        let line = ((i / self.across) as i32 + lines).clamp(0, last as i32) as usize;
        (line * self.across + i % self.across).min(self.n.max(1) - 1)
    }

    /// How far each line is from the middle one.
    fn off(&self, line: f32) -> f32 {
        line - (self.lines as f32 - 1.0) / 2.0
    }

    /// How card `i` is seen in an area `aw` by `ah` with `at` (as `place` has
    /// it) before you; and how far off that it is.
    pub fn pose(&self, look: Walls, i: usize, at: P, (aw, ah): P) -> Option<(Pose, f32)> {
        let (x, line) = self.place(i);
        let (dx, dy) = (x - at.0, line - at.1);
        let far = dx.hypot(dy);
        let near = 1.0 - smooth(0.0, 1.0, far);
        let pose = if look == Walls::Globe {
            let turn = dx * ROUND;
            if turn.abs() > PI {
                return None;
            }
            let (round, eye) = (ah * 0.66, ah * 2.7);
            let (h, out) = (round * UP * (0.90 + 0.56 * near), round * (1.0 + 0.16 * near));
            let (up, tip) = (self.off(line) * UP * (1.0 - near), self.off(at.1) * UP);
            // On the ball where it is, the ball turned to the chosen one, but
            // not all the way up or down.
            let on = |(px, py): P| {
                let (y, z) = (py * up.cos() + out * up.sin(), py * up.sin() - out * up.cos());
                let (x, z) = (px * turn.cos() - z * turn.sin(), px * turn.sin() + z * turn.cos());
                let lean = tip * 0.55 * (1.0 - near);
                let (y, z) = (y * lean.cos() + z * lean.sin(), z * lean.cos() - y * lean.sin());
                let by = eye / (eye + z + round);
                (x * by, y * by)
            };
            let (w, h) = (h * WIDE / 2.0, h / 2.0);
            let back = 1.0 - turn.cos() * up.cos();
            let gone = smooth(PI - 0.7, PI, turn.abs());
            Pose { at: [(-w, -h), (w, -h), (w, h), (-w, h)].map(on), back: (0.1 + back) * (1.0 - near), dim: (0.08 + 0.62 * smooth(0.0, 1.6, back)) * (1.0 - near), there: 1.0 - gone, mirrored: None }
        } else {
            // From inside: those at both ends come towards you.
            let one = ah * 0.93 / (self.lines as f32 - 0.05).max(1.6);
            let round = (aw * 0.62).max(ah);
            let turn = dx * one * WIDE * 1.04 / round;
            if turn.abs() > 1.25 {
                return None;
            }
            let h = one * (0.93 + 0.62 * near);
            // (Out of the wall it comes towards the middle: all of it is seen.)
            let y = self.off(line) * one * (1.0 - 0.46 * near);
            let card = Card { yaw: -turn, x: round * turn.sin(), y, z: -round * 0.75 * (1.0 - turn.cos()) - near * ah * 0.1, ..Card::flat(h * WIDE, h) };
            Pose { back: (1.0 - near) * (2.0 + turn.abs()), dim: 0.16 * (1.0 - near) + 0.42 * smooth(0.1, 1.1, turn.abs()), there: 1.0 - smooth(1.0, 1.25, turn.abs()), ..card.pose(ah * 2.4) }
        };
        Some((pose, far))
    }
}

/// How many slats the billboard has.
const SLATS: usize = 20;

/// One picture, as large as there is room for, on slats that turn over to the
/// next; and all of them small, in a row at its foot.
pub(super) fn billboard(c: &Carousel, wall: &WallSettings, area: Rect, hover: Option<Target>, items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
    let (aw, ah, n) = (area.w as f32, area.h as f32, c.paths.len());
    let (cx, y0) = (area.x as f32 + aw / 2.0, area.y as f32);
    let (came, p) = (c.intro.value(), c.pos.value().clamp(0.0, n as f32 - 1.0));
    let small = (ah * 0.15).max(34.0);
    let h = (ah - small - 26.0).min(aw / WIDE);
    let (w, x0) = (h * WIDE, cx - h * WIDE / 2.0);
    let whole = Within { from: (area.x as f32, y0 - 20.0), to: (area.right() as f32, area.bottom() as f32 + 8.0), soft: (1.0, 1.0) };
    let at = square(x0, y0, w, h);
    let bump = (c.pulse.value() * PI).sin() * 5.0;
    let (first, on) = (p.floor() as usize, p.fract());
    let target = Target::WallThumb(c.sel as u16);
    ring(c, at, 14.0, whole, items);
    // At rest (and before all of it is there) it is one picture.
    if on < 0.002 || on > 0.998 || came < 1.0 {
        let it = p.round() as usize;
        let up = (1.0 - smooth(0.0, 0.7, came)) * ah * 0.12;
        let at = super::cards::grown(at, bump).map(|(x, y)| (x, y + up));
        let rim = if hover == Some(target) { N::dot() } else { N::accent() };
        picture(c, it, at, 14.0, false, (0.0, smooth(0.0, 0.7, came)), (3.0, faded(rim, came)), (&whole, None), items);
    } else {
        items.push(Item::Quad { at, radius: 6.0, paint: Paint::Flat([0, 0, 0, 200]), rim: BARE, within: whole, over: None });
        let one = w / SLATS as f32;
        let eye = h * 1.6;
        // A side of a slat, so far turned.
        let mut side = |i: usize, k: usize, turn: f32| {
            let Some(thumb) = c.thumbs.get(&c.paths[i]) else { return };
            let (sin, cos) = turn.sin_cos();
            if cos <= 0.02 {
                return;
            }
            let mid = x0 + (k as f32 + 0.5) * one;
            let seen = |e: f32, y: f32| {
                let (x, z) = (one / 2.0 * (e * cos + sin), one / 2.0 * (1.0 - cos + e * sin));
                let near = eye / (eye + z * 3.0);
                (mid + x * near, y0 + h / 2.0 + y * h / 2.0 * near)
            };
            let (px, sw, sh) = c.sharp(i).unwrap_or_else(|| thumb.picture(w));
            let part = ((k as f32 / SLATS as f32, 0.0), ((k + 1) as f32 / SLATS as f32, 1.0));
            let paint = Paint::Picture { px: px.clone(), sw, sh, part, dim: 0.72 * (1.0 - cos) + c.behind(i), seen: (1.0, 1.0) };
            items.push(Item::Quad { at: [seen(-1.0, -1.0), seen(1.0, -1.0), seen(1.0, 1.0), seen(-1.0, 1.0)], radius: 0.0, paint, rim: BARE, within: whole, over: None });
        };
        for k in 0..SLATS {
            let wait = k as f32 / (SLATS - 1) as f32;
            let turn = smooth(0.0, 1.0, (on * 2.0 - wait).clamp(0.0, 1.0)) * PI / 2.0;
            side((first + 1).min(n - 1), k, PI / 2.0 - turn);
            side(first, k, -turn);
        }
    }
    let shown = Rect::new(x0 as u32, area.y, w as u32, h as u32);
    hits.push(Hit { area: shown, track: shown, target });
    // The row at its foot.
    let (each, y) = (small * WIDE, y0 + ah - small);
    let row = Within { from: (area.x as f32, y - 10.0), to: (area.right() as f32, y + small + 10.0), soft: (EDGE_FADE as f32, 1.0) };
    for i in 0..n {
        let d = i as f32 - p;
        let x = cx + d * (each + 8.0) - each / 2.0;
        if x + each < area.x as f32 || x > area.right() as f32 {
            continue;
        }
        let there = smooth(0.0, 1.0, (came * 1.6 - d.abs() * 0.08).clamp(0.0, 1.0));
        let at = square(x, y + (1.0 - there) * small * 0.5, each, small);
        let target = Target::WallThumb(i as u16);
        let (chosen, pointed) = (i == c.sel, hover == Some(target));
        let rim = if chosen { (2.5, N::accent()) } else if pointed { (2.5, N::dot()) } else { (1.0, N::solid(N::track())) };
        let dim = if pointed || chosen { 0.0 } else { 0.38 };
        picture(c, i, at, 7.0, false, (dim, there), (rim.0, faded(rim.1, there)), (&row, None), items);
        if Some(&c.paths[i]) == wall.current.as_ref() {
            super::cards::in_use(at, there, row, items);
        }
        let (l, r) = (x.max(area.x as f32), (x + each).min(area.right() as f32));
        if r - l >= 6.0 {
            let area = Rect::new(l as u32, y as u32, (r - l) as u32, small as u32);
            hits.push(Hit { area, track: area, target });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: P = (1600.0, 580.0);

    #[test]
    fn on_lines_the_chosen_one_is_in_front_and_all_of_it_is_seen() {
        for look in [Walls::Globe, Walls::Wall] {
            for n in [1, 4, 7, 33, 200] {
                let l = Lines::new(look, n).unwrap();
                for i in [0, n / 3, n / 2, n - 1] {
                    let seen = |k| l.pose(look, k, l.place(i), AREA);
                    let (it, _) = seen(i).unwrap();
                    assert!(it.at.iter().all(|(x, y)| x.abs() <= AREA.0 / 2.0 && y.abs() <= AREA.1 / 2.0), "{look:?} {i} of {n}: {:?}", it.at);
                    assert_eq!((it.dim, it.there), (0.0, 1.0));
                    let others = (0..n).filter(|k| *k != i).filter_map(seen);
                    assert!(others.into_iter().all(|(o, _)| o.back > it.back && o.dim > 0.0), "{look:?} {i} of {n}");
                }
            }
        }
        assert_eq!(Lines::new(Walls::Tunnel, 9), None);
    }

    #[test]
    fn on_lines_nothing_leaps() {
        for look in [Walls::Globe, Walls::Wall] {
            let l = Lines::new(look, 33).unwrap();
            // Along a line, and from one to the next.
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                for i in 0..33 {
                    let mut last: Option<Pose> = None;
                    for k in 0..=300 {
                        let by = k as f32 / 100.0;
                        let now = l.pose(look, i, (1.0 + by * dx, 1.0 + by * dy), AREA).map(|p| p.0);
                        if let (Some(a), Some(b)) = (&last, &now) {
                            assert!(a.at.iter().zip(&b.at).all(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1) < 30.0), "{look:?} {i} at {k}");
                            assert!((a.there - b.there).abs() < 0.05 && (a.dim - b.dim).abs() < 0.05, "{look:?} {i} at {k}");
                        } else if let Some(only) = last.or(now).filter(|_| k > 0) {
                            assert!(only.there < 0.1, "{look:?} {i} at {k} comes out of nothing: {}", only.there);
                        }
                        last = now;
                    }
                }
            }
        }
    }

    #[test]
    fn from_line_to_line_it_stays_among_them() {
        for n in [1, 7, 26, 33] {
            let l = Lines::new(Walls::Globe, n).unwrap();
            for i in 0..n {
                for by in [-9, -1, 1, 9] {
                    let to = l.below(i, by);
                    assert!(to < n && (l.place(to).0 == l.place(i).0 || to == n - 1), "{n}: {i} {by} {to}");
                }
            }
        }
        assert_eq!(Lines::new(Walls::Wall, 33).unwrap().below(0, 1), 11);
    }
}
