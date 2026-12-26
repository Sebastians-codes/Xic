//! The looks of the picker whose cards stand in space: where a card is seen
//! that is so many places from the chosen one. All of it follows from the
//! sprung selection, so that the whole of it moves as that glides. Pure.

use super::*;
use crate::ui::render::quad::{Over, Paint, Within};

pub(super) type P = (f32, f32);

/// A picture's shape.
pub(super) const WIDE: f32 = THUMB_W as f32 / THUMB_H as f32;
/// How far off the eye is, in heights of the pictures' area.
const EYE: f32 = 3.2;

/// How much of a card is seen again on the floor.
const FLOOR: f32 = 0.24;
/// No rim.
pub(super) const BARE: (f32, N::Rgba) = (0.0, [0; 4]);

/// Where a card shows, and the one that will lie over it.
pub(super) type Place<'a> = (&'a Within, Option<Over>);

/// How a card is seen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pose {
    /// Its corners from the left top one on, clockwise, from the middle of the
    /// area.
    pub at: [P; 4],
    /// How far back it is: what is nearer lies over it.
    pub back: f32,
    pub dim: f32,
    /// How much of it is there (0 to 1).
    pub there: f32,
    /// Its foot, upside down on the floor below.
    pub mirrored: Option<[P; 4]>,
}

/// A card in space, `w` by `h` about its middle: turned about the upright line
/// through that (`yaw`), tipped about the level one (`pitch`) and rolled as a
/// wheel is, then put at `(x, y, z)`.
pub(super) struct Card {
    pub w: f32,
    pub h: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Card {
    pub fn flat(w: f32, h: f32) -> Self {
        Self { w, h, yaw: 0.0, pitch: 0.0, roll: 0.0, x: 0.0, y: 0.0, z: 0.0 }
    }

    /// Where a point of it is seen from `eye` before the screen.
    fn seen(&self, (px, py): P, eye: f32) -> P {
        let (sin, cos) = self.roll.sin_cos();
        let (x, y) = (px * cos - py * sin, px * sin + py * cos);
        let (y, z) = (y * self.pitch.cos(), y * self.pitch.sin());
        let (x, z) = (x * self.yaw.cos() - z * self.yaw.sin(), x * self.yaw.sin() + z * self.yaw.cos());
        let near = eye / (eye + self.z + z).max(eye * 0.2);
        ((self.x + x) * near, (self.y + y) * near)
    }

    fn corners(&self, eye: f32, top: f32, bottom: f32) -> [P; 4] {
        let side = self.w / 2.0;
        [(-side, top), (side, top), (side, bottom), (-side, bottom)].map(|p| self.seen(p, eye))
    }

    pub fn pose(&self, eye: f32) -> Pose {
        let half = self.h / 2.0;
        Pose { at: self.corners(eye, -half, half), back: self.z, dim: 0.0, there: 1.0, mirrored: None }
    }
}

/// From 0 at `a` to 1 at `b`, gently.
pub(super) fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How high an area each of these looks likes, and how high a card is in it.
pub(super) fn high(look: Walls) -> u32 {
    match look {
        Walls::Slices => 270,
        Walls::Film => 190,
        Walls::Bubbles => 420,
        _ if space::large(look) => 580,
        _ => 340,
    }
}

/// How far to each side there are cards to see.
pub(super) fn reach(look: Walls) -> f32 {
    match look {
        Walls::Ring => 6.0,
        Walls::Deck => 5.0,
        Walls::Fan => 6.0,
        _ if space::large(look) => space::reach(look),
        _ => 9.0,
    }
}

/// How the card `d` places after the chosen one is seen in an area `aw` by
/// `ah`; `None` where it isn't. `odd` is a number of its own.
pub(super) fn pose(look: Walls, aside: bool, d: f32, (aw, ah): P, odd: u32) -> Option<Pose> {
    let (far, eye) = (d.abs(), EYE * ah);
    if far >= if aside { 9.0 } else { reach(look) } {
        return None;
    }
    if aside {
        // On a drum, whose axle is level.
        let w = aw * 0.92;
        let h = w / WIDE;
        let (turn, round) = (d * 0.42, h * 2.55);
        if turn.abs() > 1.45 {
            return None;
        }
        let eye = EYE * w;
        let card = Card { pitch: -turn, y: round * turn.sin(), z: round * (1.0 - turn.cos()), ..Card::flat(w, h) };
        return Some(Pose { dim: 0.55 * smooth(0.0, 2.5, far), there: 1.0 - smooth(1.15, 1.45, turn.abs()), ..card.pose(eye) });
    }
    if space::large(look) {
        return space::pose(look, d, (aw, ah), odd);
    }
    Some(match look {
        Walls::Film => {
            let h = ah - 2.0 * HOLES;
            let w = h * WIDE;
            let x = d * (w + 10.0);
            Pose { dim: 0.4 * smooth(0.0, 1.0, far), there: 1.0 - smooth(7.0, 9.0, far), back: far, ..Card { x, ..Card::flat(w, h) }.pose(f32::MAX) }
        }
        Walls::Flow => {
            // Turned to the chosen one, which faces you. (Each is seen as if
            // from right before it: they stand all alike.)
            let h = ah * 0.76;
            let (w, one) = (h * WIDE, d.clamp(-1.0, 1.0));
            let card = Card { yaw: one * 1.05, y: -ah * 0.09, z: one.abs() * w * 0.3, ..Card::flat(w, h) };
            let along = one * w * 0.6 + (d - one) * w * 0.17;
            let on = |at: [P; 4]| at.map(|(x, y)| (x + along, y));
            let under = on(card.corners(eye, h * (0.5 + FLOOR) + 4.0, h * 0.5 + 4.0));
            let pose = card.pose(eye);
            Pose { at: on(pose.at), dim: 0.42 * one.abs(), there: 1.0 - smooth(7.5, 9.0, far), back: far, mirrored: Some(under) }
        }
        Walls::Ring => {
            // Around a turntable seen from above; those at the back are seen
            // from behind.
            let h = ah * 0.66;
            let w = h * WIDE;
            let (turn, round) = (d * std::f32::consts::TAU / 12.0, (w * 2.1).min(aw * 0.5));
            let z = round * (1.0 - turn.cos());
            let card = Card { yaw: turn, x: round * turn.sin(), y: ah * 0.15 - z * 0.21, z, ..Card::flat(w, h) };
            Pose { dim: 0.6 * smooth(0.0, 2.0 * round, z), there: 1.0 - smooth(5.2, 6.0, far), ..card.pose(eye) }
        }
        Walls::Fan => {
            // Held as a hand of cards, the chosen one pulled out.
            let (out, turn) = (1.0 - smooth(0.0, 1.0, far), d * 0.135);
            let h = ah * (0.56 + 0.14 * out);
            let round = ah * 2.4;
            let up = ah * (0.08 - 0.1 * out);
            let card = Card { roll: turn, x: round * turn.sin(), y: round * (1.0 - turn.cos()) + up, ..Card::flat(h * WIDE, h) };
            Pose { dim: 0.34 * (1.0 - out), there: 1.0 - smooth(5.0, 6.0, far), back: far, ..card.pose(eye) }
        }
        _ => {
            // Dealt from the pile on the right, and on to the one on the left.
            let h = ah * 0.84;
            let w = h * WIDE;
            let (side, gone) = (d.signum(), smooth(0.0, 1.0, far));
            let lie = (odd.wrapping_mul(2_654_435_761) >> 20) as f32 / 4096.0 - 0.5;
            let arc = (gone * std::f32::consts::PI).sin();
            let card = Card {
                roll: side * 0.24 * arc + gone * lie * 0.36,
                yaw: -side * 0.95 * arc,
                x: side * gone * (w * 1.12).min(aw * 0.44) + gone * lie * 26.0,
                y: ah * 0.03 * gone - arc * ah * 0.03,
                z: gone * h * 1.3 - arc * h * 0.12,
                ..Card::flat(w, h)
            };
            Pose { dim: 0.4 * gone + 0.06 * (far - 1.0).max(0.0), there: 1.0 - smooth(3.5, 5.0, far), back: far, ..card.pose(eye) }
        }
    })
}

/// How much of a film is above its pictures, and below them.
const HOLES: f32 = 24.0;

/// The film behind those pictures, which runs on with them: `along` is how far.
fn film(area: Rect, along: f32, within: Within, items: &mut Vec<Item>) {
    let (x0, y0, w, h) = (area.x as f32, area.y as f32, area.w as f32, area.h as f32);
    items.push(Item::Quad { at: square(x0, y0, w, h), radius: 0.0, paint: Paint::Flat([0, 0, 0, 110]), rim: BARE, within, over: None });
    let first = -along.rem_euclid(26.0);
    for k in 0..(w / 26.0) as u32 + 2 {
        let x = x0 + first + k as f32 * 26.0;
        for y in [y0 + (HOLES - 9.0) / 2.0, y0 + h - (HOLES + 9.0) / 2.0] {
            items.push(Item::Quad { at: square(x, y, 13.0, 9.0), radius: 2.5, paint: Paint::Flat(N::bar_bg()), rim: BARE, within, over: None });
        }
    }
}

/// The bubbles: round pictures packed as honey is, larger the nearer they are
/// to the chosen one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bubbles {
    across: usize,
    n: usize,
    /// From one to the next.
    apart: f32,
    /// What they are in.
    area: P,
}

/// How far from line to line, and how large one far off, one near the chosen
/// one and that itself is, all in what is from one to the next.
const LINE: f32 = 0.87;
const SMALL: f32 = 0.74;
const NEAR: f32 = 0.84;
const LARGE: f32 = 1.7;
/// How far the large one pushes its neighbours off.
const PUSH: f32 = 0.31;

impl Bubbles {
    /// As large as all of them fit `area`; those that would be too small for
    /// that go on below it.
    pub fn new(n: usize, area: P) -> Self {
        let n = n.max(1);
        let fits = |across: usize| {
            let lines = n.div_ceil(across) as f32;
            (area.0 / (across as f32 + 0.5 + PUSH)).min(area.1 / ((lines - 1.0) * LINE + 1.0 + PUSH))
        };
        let best = (1..=n).map(|a| (a, fits(a))).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((1, 1.0));
        let (across, apart) = if best.1 >= 72.0 { best } else { (((area.0 / 72.0 - 0.8) as usize).max(1), 72.0) };
        Self { across, n, apart: apart.min(area.1 / (LARGE + 0.1)).min(170.0), area }
    }

    fn lines(&self) -> usize {
        self.n.div_ceil(self.across)
    }

    /// Where bubble `i` is among them, from their middle.
    pub fn place(&self, i: usize) -> P {
        let (line, k) = (i / self.across, i % self.across);
        // (The last ones are in the middle of their line.)
        let left = (self.across - (self.n - line * self.across).min(self.across)) / 2;
        let x = (left + k) as f32 + (line % 2) as f32 * 0.5 - (self.across as f32 - 1.0) / 2.0 - if self.lines() > 1 { 0.25 } else { 0.0 };
        (x * self.apart, (line as f32 - (self.lines() as f32 - 1.0) / 2.0) * LINE * self.apart)
    }

    /// The one `lines` below `i`; the nearest there is.
    pub fn below(&self, i: usize, lines: i32) -> usize {
        let line = (i / self.across) as i32 + lines;
        let line = line.clamp(0, self.lines() as i32 - 1) as usize * self.across;
        let far = |k: &usize| (self.place(*k).0 - self.place(i).0).abs();
        (line..(line + self.across).min(self.n)).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(i)
    }

    /// Where bubble `i` is seen from the middle of the area, and how large,
    /// with the large one at `look` among them.
    pub fn seen(&self, i: usize, look: P) -> (P, f32) {
        let at = self.place(i);
        let (x, y) = (at.0 - look.0, at.1 - look.1);
        let far = x.hypot(y) / self.apart;
        let near = 1.0 - smooth(0.0, 1.0, far);
        let size = SMALL + (NEAR - SMALL) * (1.0 - smooth(1.0, 3.5, far)) + (LARGE - NEAR) * near;
        let push = PUSH * smooth(0.0, 1.0, far) * (1.0 - smooth(1.0, 4.0, far));
        let by = if far > 0.01 { 1.0 + push / far } else { 1.0 };
        // All of the large one is in the area.
        let shift = |at: f32, all: f32| {
            let most = ((all - self.apart * LARGE) / 2.0 - 5.0).max(0.0);
            at.clamp(-most, most)
        };
        let middle = (shift(look.0, self.area.0), shift(look.1, self.area.1));
        ((middle.0 + x * by, middle.1 + y * by), size * self.apart)
    }

    /// How far off `(x, y)` is from the large one, in bubbles.
    fn far(&self, i: usize, look: P) -> f32 {
        let at = self.place(i);
        (at.0 - look.0).hypot(at.1 - look.1) / self.apart
    }
}

/// The corners of what stands straight.
pub(super) fn square(x: f32, y: f32, w: f32, h: f32) -> [P; 4] {
    [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

/// Wallpaper `i` on a card, so dark, so much of it there and with that rim;
/// until its picture is there, the card is empty.
#[allow(clippy::too_many_arguments)]
pub(super) fn picture(c: &Carousel, i: usize, at: [P; 4], radius: f32, round: bool, (dim, there): P, rim: (f32, N::Rgba), (within, over): Place, items: &mut Vec<Item>) {
    let thumb = c.thumbs.get(&c.paths[i]);
    let come = thumb.map_or(0.0, Thumb::come);
    if come < 1.0 {
        items.push(Item::Quad { at, radius, paint: Paint::Flat(faded(N::solid(N::track()), there)), rim: (rim.0, faded(rim.1, there)), within: *within, over });
    }
    if let Some(thumb) = thumb {
        let across = far(at[0], at[1]).max(far(at[3], at[2]));
        // (On a round one there is the middle of it.)
        let side = if round { (1.0 - 1.0 / WIDE) / 2.0 } else { 0.0 };
        let across = across / (1.0 - 2.0 * side);
        let (px, sw, sh) = thumb.picture(across);
        let there = there * come;
        let mut put = |px: &Arc<Vec<u32>>, sw, sh, there: f32| items.push(Item::Quad { at, radius, paint: Paint::Picture { px: px.clone(), sw, sh, part: ((side, 0.0), (1.0 - side, 1.0)), dim, seen: (there, there) }, rim, within: *within, over });
        // (Drawn larger than the thumbnail is, by the sharper one, once that
        // has come.)
        let sharp = c.sharp(i).filter(|_| across > sw as f32 && sw == THUMB_W);
        let sharper = c.sharper();
        if sharp.is_none() || sharper < 1.0 {
            put(px, sw, sh, there);
        }
        if let Some((px, sw, sh)) = sharp {
            put(px, sw, sh, there * sharper);
        }
    }
}

/// The mark on the wallpaper in use, told on any picture.
pub(super) fn in_use(at: [P; 4], there: f32, within: Within, items: &mut Vec<Item>) {
    let (x, y) = (at[1].0 + (at[3].0 - at[1].0) * 0.07 - 6.0, at[1].1 + (at[3].1 - at[1].1) * 0.1 - 6.0);
    let there = there * within.seen(x + 6.0, y + 6.0);
    items.push(Item::Pill { x, y, w: 12.0, h: 12.0, color: faded(N::on_accent(), there) });
    items.push(Item::Pill { x: x + 2.0, y: y + 2.0, w: 8.0, h: 8.0, color: faded(N::accent(), there) });
}

/// The ring that runs off a card once it was taken.
pub(super) fn ring(c: &Carousel, at: [P; 4], radius: f32, within: Within, items: &mut Vec<Item>) {
    if c.pulse.is_active() {
        let t = c.pulse.value();
        items.push(Item::Quad { at: grown(at, 3.0 + 34.0 * t), radius: radius + 34.0 * t, paint: Paint::Flat(faded(N::accent(), (1.0 - t) * 0.7)), rim: BARE, within, over: None });
    }
}

fn far(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn center(area: Rect) -> P {
    (area.x as f32 + area.w as f32 / 2.0, area.y as f32 + area.h as f32 / 2.0)
}

/// `at` larger by `by` on each side.
pub(super) fn grown(at: [P; 4], by: f32) -> [P; 4] {
    let (cx, cy) = (at.iter().map(|p| p.0).sum::<f32>() / 4.0, at.iter().map(|p| p.1).sum::<f32>() / 4.0);
    at.map(|(x, y)| {
        let far = (x - cx).hypot(y - cy).max(1.0);
        let k = (far + by * std::f32::consts::SQRT_2) / far;
        (cx + (x - cx) * k, cy + (y - cy) * k)
    })
}

pub(super) fn faded(c: N::Rgba, there: f32) -> N::Rgba {
    [c[0], c[1], c[2], (c[3] as f32 * there.clamp(0.0, 1.0)) as u8]
}

/// A card to be drawn, and what is told of it.
struct Shown {
    i: usize,
    at: [P; 4],
    radius: f32,
    pose: Pose,
    round: bool,
}

/// The cards in `area`, the furthest first, and their targets, the nearest
/// first.
pub(super) fn draw(c: &Carousel, wall: &WallSettings, area: Rect, hover: Option<Target>, items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
    let (cx, cy) = center(area);
    let (size, n) = ((area.w as f32, area.h as f32), c.paths.len());
    let came = c.intro.value();
    // They come in turning, those further off a little later.
    let p = c.pos.value() - (1.0 - came) * 1.6;
    let come = |far: f32| smooth(0.0, 1.0, (came * (1.0 + 0.5) - far * 0.08).clamp(0.0, 1.0));
    // They go to nothing at both ends, and a hand of cards at its foot.
    let (x0, y0, x1, y1) = (area.x as f32, area.y as f32, area.right() as f32, area.bottom() as f32);
    let (below, soft) = match c.look {
        _ if c.aside => (0.0, 40.0),
        _ if space::large(c.look) => (0.0, 34.0),
        Walls::Fan => (0.0, 44.0),
        _ => (12.0, 6.0),
    };
    let within = Within { from: (x0, y0 - 12.0 - if c.aside { 0.0 } else { soft }), to: (x1, y1 + below), soft: (if c.aside { 1.0 } else if space::large(c.look) { 2.0 * EDGE_FADE as f32 } else { EDGE_FADE as f32 }, soft) };
    if c.look == Walls::Film && !c.aside {
        film(area, p * ((size.1 - 2.0 * HOLES) * WIDE + 10.0), within, items);
    }
    if c.look == Walls::Tunnel && !c.aside {
        space::frames(p, came, area, within, items);
    }
    let mut all: Vec<Shown> = Vec::new();
    if let Some(bubbles) = c.bubbles {
        let look = (c.at.0.value(), c.at.1.value());
        for i in 0..n {
            let ((x, y), d) = bubbles.seen(i, look);
            let far = bubbles.far(i, look);
            // They come up out of the large one.
            let came = come(far);
            let r = d / 2.0 * (0.3 + 0.7 * came);
            let (x, y) = (cx + x * (0.5 + 0.5 * came), cy + y * (0.5 + 0.5 * came));
            if (x - cx).abs() - r > size.0 / 2.0 || (y - cy).abs() - r > size.1 / 2.0 {
                continue;
            }
            let at = [(x - r, y - r), (x + r, y - r), (x + r, y + r), (x - r, y + r)];
            let pose = Pose { at, back: far, dim: 0.3 * smooth(0.5, 4.0, far), there: came, mirrored: None };
            all.push(Shown { i, at, radius: r, pose, round: true });
        }
    } else if let Some(lines) = c.lines {
        let at = (c.at.0.value(), c.at.1.value());
        for i in 0..n {
            let Some((mut pose, far)) = lines.pose(c.look, i, at, size) else { continue };
            // They come out of the middle of it.
            let came = come(far);
            pose.there *= came;
            let by = 0.72 + 0.28 * came;
            let at = pose.at.map(|(x, y)| (cx + x * by, cy + y * by));
            all.push(Shown { i, at, radius: 10.0, pose, round: false });
        }
    } else {
        let reach = reach(c.look).ceil() as usize + 1;
        for i in (p.max(0.0) as usize).saturating_sub(reach)..(p.max(0.0) as usize + reach + 1).min(n) {
            let d = i as f32 - p;
            let Some(mut pose) = pose(c.look, c.aside, d, size, i as u32) else { continue };
            let came = come(d.abs());
            pose.there *= came;
            let (dx, dy) = (cx, cy + (1.0 - came) * size.1 * 0.16);
            let on = |at: [P; 4]| at.map(|(x, y)| (x + dx, y + dy));
            pose.mirrored = pose.mirrored.map(on);
            all.push(Shown { i, at: on(pose.at), radius: 12.0, pose, round: false });
        }
    }
    if space::large(c.look) && !c.aside {
        // It leans into the turn.
        let (sin, cos) = c.lean().sin_cos();
        for s in &mut all {
            s.at = s.at.map(|(x, y)| (cx + (x - cx) * cos - (y - cy) * sin, cy + (x - cx) * sin + (y - cy) * cos));
        }
    }
    all.sort_by(|a, b| b.pose.back.total_cmp(&a.pose.back));
    let bump = (c.pulse.value() * std::f32::consts::PI).sin() * 7.0;
    // The next one nearer hides much of a card, if all of it is there.
    let hides = |s: &Shown| s.pose.there >= 1.0 && c.thumbs.get(&c.paths[s.i]).is_some_and(|t| t.come() >= 1.0);
    let bumped = |s: &Shown| if s.i == c.sel { grown(s.at, bump) } else { s.at };
    for (k, s) in all.iter().enumerate() {
        let nearer = if s.i as f32 > p { s.i.wrapping_sub(1) } else { s.i + 1 };
        let over = all[k + 1..].iter().find(|o| o.i == nearer && !o.round && hides(o));
        // (On the floor it does so as well.)
        let floor = over.and_then(|o| o.pose.mirrored).map(|at| Over { at, radius: 0.0 });
        let over = over.map(|o| Over { at: bumped(o), radius: o.radius });
        let target = Target::WallThumb(s.i as u16);
        let (chosen, pointed) = (s.i == c.sel, hover == Some(target));
        let at = bumped(s);
        let there = s.pose.there;
        if there <= 0.02 {
            continue;
        }
        if chosen {
            ring(c, at, s.radius, within, items);
        }
        let rim = match c.look {
            _ if chosen => (3.0, N::accent()),
            _ if pointed => (3.0, N::dot()),
            Walls::Film | Walls::Bubbles => BARE,
            // A dark picture is told from what is behind it.
            _ => (1.0, N::solid(N::track())),
        };
        let dim = if pointed { 0.0 } else { s.pose.dim } + c.behind(s.i);
        if let (Some(under), Some(thumb)) = (s.pose.mirrored, c.thumbs.get(&c.paths[s.i])) {
            let (px, sw, sh) = thumb.picture(1.0);
            let there = there * thumb.come();
            items.push(Item::Quad { at: under, radius: 0.0, paint: Paint::Picture { px: px.clone(), sw, sh, part: ((0.0, 1.0 - FLOOR), (1.0, 1.0)), dim, seen: (0.0, 0.26 * there) }, rim: BARE, within, over: floor });
        }
        picture(c, s.i, at, s.radius, s.round, (dim, there), rim, (&within, over), items);
        if Some(&c.paths[s.i]) == wall.current.as_ref() && !s.round {
            in_use(at, there, within, items);
        }
        let ends = |of: fn(&P) -> f32| at.iter().map(of).fold((f32::MAX, f32::MIN), |(l, m), v| (l.min(v), m.max(v)));
        let ((l, r), (t, b)) = (ends(|p| p.0), ends(|p| p.1));
        let (l, t) = (l.max(area.x as f32), t.max(area.y as f32));
        let (r, b) = (r.min(area.right() as f32), b.min(area.bottom() as f32));
        if r - l >= 6.0 && b - t >= 6.0 && there > 0.3 {
            let area = Rect::new(l as u32, t as u32, (r - l) as u32, (b - t) as u32);
            hits.push(Hit { area, track: area, target });
        }
    }
    hits.reverse();
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: P = (1100.0, 340.0);
    const LOOKS: [Walls; 8] = [Walls::Flow, Walls::Ring, Walls::Fan, Walls::Deck, Walls::Film, Walls::Tunnel, Walls::Galaxy, Walls::Spiral];

    fn all() -> impl Iterator<Item = (Walls, bool, P)> {
        LOOKS.into_iter().map(|l| (l, false, AREA)).chain([(Walls::Ring, true, (312.0, 700.0))])
    }

    #[test]
    fn the_chosen_card_is_in_front_and_all_of_it_is_seen() {
        for (look, aside, area) in all() {
            let it = pose(look, aside, 0.0, area, 7).unwrap();
            assert!(it.at.iter().all(|(x, y)| x.abs() <= area.0 / 2.0 && y.abs() <= area.1 / 2.0), "{look:?}: {:?}", it.at);
            assert_eq!((it.dim, it.there), (0.0, 1.0), "{look:?}");
            for d in [-3.0, -2.0, -1.0, 1.0, 2.0, 3.0] {
                let Some(other) = pose(look, aside, d, area, 3) else { continue };
                if look == Walls::Tunnel && !aside && d < 0.0 {
                    // (It is past you: before the chosen one, but beside it.)
                    let clear = |p: &P| p.0.abs() > it.at[1].0 || p.1.abs() > it.at[2].1;
                    assert!(other.at.iter().all(clear) && other.back < it.back, "{d}: {:?}", other.at);
                    continue;
                }
                assert!(other.back > it.back && other.dim > 0.0, "{look:?} {d}");
            }
        }
    }

    /// Nothing jumps as the selection glides from one card to the next.
    #[test]
    fn a_card_moves_without_a_leap() {
        for (look, aside, area) in all() {
            let mut last: Option<Pose> = None;
            for k in -2000..=2000 {
                let now = pose(look, aside, k as f32 / 100.0, area, 5);
                if let (Some(a), Some(b)) = (&last, &now) {
                    for (p, q) in a.at.iter().zip(&b.at) {
                        assert!((p.0 - q.0).hypot(p.1 - q.1) < area.0 * 0.03, "{look:?} at {k}: {p:?} {q:?}");
                    }
                    assert!((a.there - b.there).abs() < 0.03 && (a.dim - b.dim).abs() < 0.03, "{look:?} at {k}");
                } else if let Some(only) = last.or(now) {
                    assert!(only.there < 0.05, "{look:?} at {k} comes out of nothing");
                }
                last = now;
            }
        }
    }

    #[test]
    fn bubbles_are_apart_and_the_chosen_one_is_the_largest_and_seen() {
        let area = (1800.0, 420.0);
        for n in [1, 2, 9, 33, 200] {
            let b = Bubbles::new(n, area);
            for chosen in [0, n / 3, n / 2, n - 1] {
                let at: Vec<_> = (0..n).map(|i| b.seen(i, b.place(chosen))).collect();
                let ((x, y), large) = at[chosen];
                assert!(x.abs() + large / 2.0 <= area.0 / 2.0 && y.abs() + large / 2.0 <= area.1 / 2.0, "{n} {chosen}: {x} {y} {large}");
                for (i, (p, d)) in at.iter().enumerate() {
                    assert!(i == chosen || *d < large * 0.6);
                    for (k, (q, e)) in at[..i].iter().enumerate() {
                        assert!((p.0 - q.0).hypot(p.1 - q.1) > (d + e) / 2.0, "{n} {chosen}: {i} and {k}");
                    }
                }
                let next = b.below(chosen, 1);
                assert!(b.place(next).1 > b.place(chosen).1 || chosen / b.across == b.lines() - 1);
                assert!(next < n && b.below(chosen, -99) < b.across);
            }
        }
        assert_eq!(Bubbles::new(0, area).seen(0, (0.0, 0.0)).0, (0.0, 0.0));
    }

    /// Few or many, they take up most of the room.
    #[test]
    fn bubbles_fill_their_area() {
        for n in [18, 33, 60, 150] {
            let b = Bubbles::new(n, (1800.0, 420.0));
            let wide = b.across as f32 * b.apart;
            assert!(wide > 1100.0 && b.apart >= 72.0, "{n}: {b:?}");
        }
    }
}
