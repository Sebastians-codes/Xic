//! The rings as pixels, with edges smoothed by how much of each pixel they cover.

use std::f64::consts::TAU;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use qxtui::Rect;

use super::arcs::{Arc, LEVELS};
use super::ink::over;

/// Pixels left open between two rings, and between two pieces of one.
const RING_GAP: f64 = 2.0;
const PIECE_GAP: f64 = 1.5;
/// How far the shadow of a raised piece falls, and how far down it lies.
const SHADOW: f64 = 12.0;
const FALL: f64 = 4.0;
/// What is left free around the rings for what stands out, in pixels.
const ROOM: f64 = 16.0;
/// The open middle's share of the radius: it has to hold five rows of text.
const HOLLOW: f64 = 0.4;

/// A piece of a ring as it is painted.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    /// The same for the same piece in another picture.
    pub id: u64,
    pub ring: u32,
    pub from: f64,
    pub to: f64,
    pub colour: [u8; 3],
    /// How many pixels its inner and outer edge lie beyond the ring's.
    pub push: [f32; 2],
    /// How far it is lifted off the rings, from 0 to 1; its shadow says so.
    pub raised: f32,
}

impl Slice {
    /// `part` of the way to `new`.
    pub(super) fn towards(&self, new: &Slice, part: f32) -> Slice {
        let at = |a: f64, b: f64| a + (b - a) * f64::from(part);
        let soft = |a: f32, b: f32| a + (b - a) * part;
        let mix = |n: usize| soft(self.colour[n].into(), new.colour[n].into()).round() as u8;
        Slice {
            from: at(self.from, new.from),
            to: at(self.to, new.to),
            colour: [mix(0), mix(1), mix(2)],
            push: [soft(self.push[0], new.push[0]), soft(self.push[1], new.push[1])],
            raised: soft(self.raised, new.raised),
            ..new.clone()
        }
    }
}

/// Where the rings are in a picture of some size, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dial {
    pub width: i32,
    pub height: i32,
    /// The radius of the open middle, and of each ring.
    pub middle: f64,
    pub ring: f64,
    /// What the gaps between pieces are measured by: 1 but for a picture that is shown larger.
    pub scale: f64,
    /// What is left free around the rings, for what stands out.
    pub room: f64,
}

impl Dial {
    /// The largest dial that a picture of this size holds.
    pub fn fit(width: i32, height: i32) -> Self {
        let outer = f64::from(width.min(height)) / 2.0 - ROOM - 1.0;
        let middle = (outer * HOLLOW).max(0.0);
        let ring = (outer - middle) / f64::from(LEVELS);
        Self { width, height, middle, ring, scale: 1.0, room: ROOM }
    }

    /// The radius of the rings' outer edge.
    pub fn outer(&self) -> f64 {
        self.middle + self.ring * f64::from(LEVELS)
    }

    /// The radius within which nothing is ever painted, whatever glides or stands out.
    pub fn open(&self) -> f64 {
        (self.middle - 1.0).max(0.0)
    }

    /// The ring and turn of a point of the picture; None in the middle and beyond the rings.
    pub fn at(&self, x: f64, y: f64) -> Option<(u32, f64)> {
        let (dx, dy) = (x - f64::from(self.width) / 2.0, y - f64::from(self.height) / 2.0);
        let out = dx.hypot(dy) - self.middle;
        let ring = (out / self.ring).floor();
        (out >= 0.0 && ring < f64::from(LEVELS)).then(|| (ring as u32, turn(dx, dy)))
    }

    pub fn in_middle(&self, x: f64, y: f64) -> bool {
        let (dx, dy) = (x - f64::from(self.width) / 2.0, y - f64::from(self.height) / 2.0);
        dx.hypot(dy) < self.middle
    }
}

/// What of a layout fills the circle: the turns from `from` to `to`, and the rings from
/// `down` outwards. A glide goes from one window to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub from: f64,
    pub to: f64,
    pub down: f64,
}

impl Window {
    pub const WHOLE: Window = Window { from: 0.0, to: 1.0, down: 0.0 };

    /// `part` of the way from the whole layout to the pieces below `arc`.
    pub fn towards(arc: &Arc, part: f64) -> Window {
        let from = arc.from * part;
        let to = 1.0 - (1.0 - arc.to) * part;
        Window { from, to, down: f64::from(arc.ring + 1) * part }
    }
}

/// How far round a point lies, clockwise from the top. A polynomial, several times as fast as
/// `atan2` and off by less than a hundredth of a pixel on the largest rings.
fn turn(dx: f64, dy: f64) -> f64 {
    let (across, up) = (dx.abs(), dy.abs());
    let z = across.min(up) / across.max(up).max(f64::MIN_POSITIVE);
    let w = z * z;
    let odd = [0.999_977_26, -0.332_623_47, 0.193_543_46, -0.116_432_87, 0.052_653_32];
    let sum = odd.iter().rev().fold(-0.011_721_20, |sum, c| sum * w + c);
    let mut turn = z * sum / TAU;
    if across > up {
        turn = 0.25 - turn;
    }
    if dy > 0.0 {
        turn = 0.5 - turn;
    }
    if dx < 0.0 {
        turn = 1.0 - turn;
    }
    turn.fract()
}

/// How far to each side of an edge a pixel is partly covered, and a little more.
const SOFT: f64 = 0.75;

/// What one picture of the rings is: the pieces, where they are and what of them is shown.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub slices: &'a [Slice],
    pub window: Window,
}

/// The order of a pixel's colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Rgba,
    Bgra,
}

/// Rows of RGBA, see-through where there is no piece.
pub fn paint(slices: &[Slice], dial: Dial, window: Window) -> Vec<u8> {
    let (width, height) = (dial.width.max(0) as usize, dial.height.max(0) as usize);
    let mut pixels = vec![0; width * height * 4];
    let scene = Scene { slices, window };
    paint_into(&mut pixels, width * 4, dial, Order::Rgba, scene, None, whole(dial));
    pixels
}

/// All of a dial's picture.
pub fn whole(dial: Dial) -> Rect {
    Rect::new(0, 0, dial.width.max(0), dial.height.max(0))
}

/// The pixels a slice of the whole layout can have a part in, its shadow with them.
pub fn reach(slice: &Slice, dial: Dial) -> Rect {
    let (cx, cy) = (f64::from(dial.width) / 2.0, f64::from(dial.height) / 2.0);
    let beyond = SHADOW + FALL + 1.0;
    let (inner, ends) = edges(slice, dial, 0.0);
    let (near, far) = ((inner - beyond).max(0.0), ends + beyond);
    let [left, top, right, bottom] = around([cx, cy + FALL], slice, near, far);
    let (left, top) = (left.floor() as i32, top.floor() as i32);
    let (right, bottom) = (right.ceil() as i32, bottom.ceil() as i32);
    Rect::new(left, top, right - left, bottom - top).intersect(whole(dial))
}

/// The fewest pixels that are worth more than one thread.
const SHARED: i32 = 200_000;

/// Paints `scene` over `area` of `pixels`, rows of the dial's width `stride` bytes apart.
/// `into` turns the picture that far into another one, weighed by how solid each is.
pub fn paint_into(
    pixels: &mut [u8],
    stride: usize,
    dial: Dial,
    order: Order,
    scene: Scene<'_>,
    into: Option<(Scene<'_>, f64)>,
    area: Rect,
) {
    let area = area.intersect(whole(dial));
    if area.is_empty() {
        return;
    }
    let width = dial.width as usize;
    let span = area.x as usize..(area.x + area.w) as usize;
    let (first, end) = (area.y as usize, (area.y + area.h) as usize);
    let threads = match area.w.saturating_mul(area.h) {
        ..SHARED => 1,
        _ => std::thread::available_parallelism().map_or(1, |n| n.get().min(8)),
    };
    // many thin bands, so a thread with the empty top takes more of them
    let band = ((end - first) / (threads * 8)).max(8);
    let layer = Layer::new(scene, dial, order);
    let other = into.map(|(scene, part)| (Layer::new(scene, dial, order), part));
    let bands = pixels[stride * first..stride * end].chunks_mut(stride * band).enumerate();
    let bands = Mutex::new(bands);
    let work = || {
        let mut marked = vec![false; width];
        let mut second = vec![0; if other.is_some() { width * 4 } else { 0 }];
        loop {
            let next = bands.lock().unwrap_or_else(PoisonError::into_inner).next();
            let Some((n, rows)) = next else { break };
            let top = first + n * band;
            let near = layer.near(top, top + band);
            let near_other = other.as_ref().map(|(l, _)| l.near(top, top + band));
            for (y, row) in rows.chunks_mut(stride).enumerate() {
                let row = &mut row[..width * 4];
                layer.row(row, top + y, span.clone(), &near, &mut marked);
                if let Some(((layer, part), near)) = other.as_ref().zip(near_other.as_ref()) {
                    layer.row(&mut second, top + y, span.clone(), near, &mut marked);
                    let bytes = span.start * 4..span.end * 4;
                    fade(&mut row[bytes.clone()], &second[bytes], *part);
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(work);
        }
        work();
    });
}

/// `pixels` turned `part` of the way into `into`.
fn fade(pixels: &mut [u8], into: &[u8], part: f64) {
    let part = (part * 256.0) as u32;
    for (a, b) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(into.as_chunks::<4>().0) {
        let (from, to) = (u32::from(a[3]) * (256 - part), u32::from(b[3]) * part);
        let both = from + to;
        if both == 0 || a == b {
            continue;
        }
        for c in 0..3 {
            a[c] = ((u32::from(a[c]) * from + u32::from(b[c]) * to) / both) as u8;
        }
        a[3] = (both >> 8) as u8;
    }
}

/// Where the colour may change from one pixel to the next. Everywhere else a row runs on in
/// one colour, which is worked out once for the whole run.
#[derive(Clone, Copy)]
enum Edge {
    /// Within a pixel or so of a circle: its middle's height, the radii and the box it is in.
    Circle { cy: f64, inner: f64, outer: f64, clip: [f64; 4] },
    /// Within `margin` of a line from a point, `length` long in the direction `u`.
    Line { from: [f64; 2], u: [f64; 2], length: f64, margin: f64 },
}

impl Edge {
    fn circle(cy: f64, radius: f64, clip: [f64; 4]) -> Edge {
        Edge::Circle { cy, inner: (radius - SOFT).max(0.0), outer: radius + SOFT, clip }
    }

    /// The part of the ray at `turn` from `near` to `far` around the point `cx`, `cy`.
    fn ray([cx, cy]: [f64; 2], turn: f64, near: f64, far: f64, margin: f64) -> Edge {
        let u = [(turn * TAU).sin(), -(turn * TAU).cos()];
        let near = near.max(0.0);
        let from = [cx + u[0] * near, cy + u[1] * near];
        Edge::Line { from, u, length: (far - near).max(0.0), margin }
    }

    /// The first and last height it reaches.
    fn heights(&self) -> (f64, f64) {
        match *self {
            Edge::Circle { cy, outer, clip, .. } => {
                (clip[1].max(cy - outer), clip[3].min(cy + outer))
            }
            Edge::Line { from, u, length, margin } => {
                let other = from[1] + u[1] * length;
                (from[1].min(other) - margin, from[1].max(other) + margin)
            }
        }
    }

    /// Marks its pixels in the row whose middle is at height `y`.
    fn mark(&self, y: f64, cx: f64, marked: &mut [bool]) {
        let mut span = |from: f64, to: f64| {
            // pixels are looked at in their middle
            let first = (from - 0.5).floor().max(0.0) as usize;
            let end = ((to - 0.5).floor() + 2.0).clamp(0.0, marked.len() as f64) as usize;
            if first < end {
                marked[first..end].fill(true);
            }
        };
        match *self {
            Edge::Circle { cy, inner, outer, clip } => {
                let dy = y - cy;
                if dy.abs() > outer || y < clip[1] || y > clip[3] {
                    return;
                }
                let far = (outer * outer - dy * dy).sqrt();
                let near = (inner * inner - dy * dy).max(0.0).sqrt();
                span((cx - far).max(clip[0]), (cx - near).min(clip[2]));
                span((cx + near).max(clip[0]), (cx + far).min(clip[2]));
            }
            Edge::Line { from, u, length, margin } => {
                let dy = y - from[1];
                // how far along x, from the line's start, `a * x + b` stays within the bounds
                let within = |a: f64, b: f64, low: f64, high: f64| {
                    if a.abs() < 1e-9 {
                        let inside = b >= low && b <= high;
                        return if inside { (-1e9, 1e9) } else { (1e9, -1e9) };
                    }
                    let (p, q) = ((low - b) / a, (high - b) / a);
                    (p.min(q), p.max(q))
                };
                let across = within(-u[1], u[0] * dy, -margin, margin);
                let along = within(u[0], u[1] * dy, -margin, length + margin);
                let (low, high) = (across.0.max(along.0), across.1.min(along.1));
                if low <= high {
                    span(from[0] + low, from[0] + high);
                }
            }
        }
    }
}

/// A scene made ready to be painted row by row.
struct Layer<'a> {
    flat: Rings<'a>,
    raised: Rings<'a>,
    edges: Vec<Edge>,
    /// Where raised pieces and their shadows can be.
    shadows: Vec<Edge>,
    dial: Dial,
    window: Window,
    order: Order,
}

impl<'a> Layer<'a> {
    fn new(scene: Scene<'a>, dial: Dial, order: Order) -> Self {
        let Scene { slices, window } = scene;
        let (raised, flat): (Vec<&Slice>, Vec<&Slice>) =
            slices.iter().partition(|s| s.raised > 0.01);
        let edges = edges_of(&flat, &raised, dial, window);
        let shadows = shadows_of(&raised, dial);
        Self {
            flat: Rings::new(flat),
            raised: Rings::new(raised),
            shadows,
            edges,
            dial,
            window,
            order,
        }
    }

    /// What may change the colour in the rows from `top` to `end`.
    fn near(&self, top: usize, end: usize) -> Vec<Edge> {
        let (top, end) = (top as f64, end as f64);
        let reaches = |edge: &&Edge| {
            let (first, last) = edge.heights();
            first <= end && last >= top
        };
        self.edges.iter().filter(reaches).copied().collect()
    }

    fn row(
        &self,
        row: &mut [u8],
        y: usize,
        span: Range<usize>,
        near: &[Edge],
        marked: &mut [bool],
    ) {
        row[span.start * 4..span.end * 4].fill(0);
        let dial = self.dial;
        let outer = dial.outer() + dial.room * dial.scale;
        let (cx, cy) = (f64::from(dial.width) / 2.0, f64::from(dial.height) / 2.0);
        let dy = y as f64 + 0.5 - cy;
        if dy.abs() >= outer {
            return;
        }
        let half = (outer * outer - dy * dy).sqrt();
        let pixels = row.as_chunks_mut::<4>().0;
        let first = ((cx - half).floor().max(0.0) as usize).max(span.start);
        let end = ((cx + half).ceil() as usize).min(span.end);
        marked.fill(false);
        let height = y as f64 + 0.5;
        // first where something is raised, which is all that needs a look for it
        for shadow in &self.shadows {
            shadow.mark(height, cx, marked);
        }
        let shadowed = marked.iter().position(|&m| m).map_or(0..0, |first| {
            first..marked.iter().rposition(|&m| m).map_or(first, |last| last + 1)
        });
        marked.fill(false);
        for edge in near {
            edge.mark(height, cx, marked);
        }
        let mut x = first;
        while x < end {
            let pixel = self.pixel(x as f64 + 0.5 - cx, dy, shadowed.contains(&x));
            let next = if marked[x] {
                x + 1
            } else {
                marked[x..end].iter().position(|&m| m).map_or(end, |n| x + n)
            };
            pixels[x..next].fill(pixel);
            x = next;
        }
    }

    /// The colour at a point, from the rings' middle; `lit` where something raised may show.
    fn pixel(&self, dx: f64, dy: f64, lit: bool) -> [u8; 4] {
        let Self { dial, window, .. } = *self;
        let mut pixel = [0; 4];
        let outer = dial.outer() + dial.room * dial.scale;
        let open = dial.open();
        let square = dx * dx + dy * dy;
        if square >= outer * outer || square < open * open {
            return pixel;
        }
        let radius = square.sqrt();
        let at = turn(dx, dy);
        let turned = window.from + at * (window.to - window.from);
        let ring =
            ((radius - dial.middle) / dial.ring + window.down).floor().max(window.down.floor());
        let put = |pixel: &mut [u8; 4], [r, g, b]: [u8; 3], solid: f64| {
            let colour = if self.order == Order::Rgba { [r, g, b] } else { [b, g, r] };
            over(pixel, colour, solid);
        };
        if let Some((colour, solid)) = self
            .flat
            .under(ring as u32, turned)
            .and_then(|s| covered(s, radius, turned, dial, window))
        {
            put(&mut pixel, colour, solid);
        }
        if !lit {
            return pixel;
        }
        let lifted: [_; LEVELS as usize] = std::array::from_fn(|k| {
            self.raised
                .under(k as u32, at)
                .and_then(|s| covered(s, radius, at, dial, Window::WHOLE))
        });
        // nothing shows of a shadow that a piece lies on in full
        if !lifted.iter().flatten().any(|&(_, solid)| solid >= 1.0) {
            // the shadow is that of what lies a little higher up
            let (above, up) = (dx.hypot(dy - FALL), turn(dx, dy - FALL));
            let shade =
                (0..LEVELS).map(|k| shade(self.raised.of(k), above, up, dial)).fold(0.0, f64::max);
            if shade > 0.0 {
                put(&mut pixel, [0, 0, 0], shade);
            }
        }
        for (colour, solid) in lifted.into_iter().flatten() {
            put(&mut pixel, colour, solid);
        }
        pixel
    }
}

/// All places where [`Layer::pixel`] is not the same as its neighbour.
fn edges_of(flat: &[&Slice], raised: &[&Slice], dial: Dial, window: Window) -> Vec<Edge> {
    let (cx, cy) = (f64::from(dial.width) / 2.0, f64::from(dial.height) / 2.0);
    let all = [-1e9, -1e9, 1e9, 1e9];
    let outer = dial.outer() + dial.room * dial.scale;
    let mut radii = vec![outer, dial.open(), dial.middle];
    let rings = window.down.floor() as i32..=window.down.ceil() as i32 + LEVELS as i32;
    radii.extend(rings.map(|k| dial.middle + (f64::from(k) - window.down) * dial.ring));
    // where the turn begins again
    let mut edges = vec![Edge::ray([cx, cy], 0.0, 0.0, outer, SOFT)];
    // a gap's width is measured along the circle, which is never shorter than straight across
    let margin = PIECE_GAP * dial.scale / 2.0 + SOFT;
    let wide = window.to - window.from;
    let flat = flat.iter().map(|s| (*s, window));
    for (slice, window_of) in flat.chain(raised.iter().map(|s| (*s, Window::WHOLE))) {
        let (inner, ends) = self::edges(slice, dial, window_of.down);
        radii.extend([inner, ends]);
        let (near, far) = (inner.min(ends) - 2.0, ends.max(inner + dial.ring) + 2.0);
        for turn in [slice.from, slice.to] {
            let turn = if window_of == Window::WHOLE { turn } else { (turn - window.from) / wide };
            if (0.0..=1.0).contains(&turn) && far > 0.0 {
                edges.push(Edge::ray([cx, cy], turn, near, far, margin));
            }
        }
    }
    radii.retain(|r| *r >= 0.0 && *r <= outer);
    radii.sort_by(f64::total_cmp);
    radii.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    edges.extend(radii.into_iter().map(|r| Edge::circle(cy, r, all)));
    if !raised.is_empty() {
        let middle = [cx, cy + FALL];
        edges.push(Edge::ray(middle, 0.0, 0.0, outer + SHADOW, 1.0));
        // pieces side by side cast one shadow: nothing changes where one ends and the next begins
        let mut blocks: Vec<Slice> = Vec::new();
        for &slice in raised {
            match blocks.last_mut() {
                Some(b)
                    if (b.ring, b.to, b.push) == (slice.ring, slice.from, slice.push)
                        && b.raised == slice.raised =>
                {
                    b.to = slice.to;
                }
                _ => blocks.push(slice.clone()),
            }
        }
        for slice in &blocks {
            let (inner, ends) = self::edges(slice, dial, 0.0);
            let (near, far) = (inner - SHADOW - 1.0, ends + SHADOW + 1.0);
            let clip = around(middle, slice, near.max(0.0), far);
            // it fades outside the piece only, and is even all over beneath it
            for edge in [inner, ends] {
                let outwards = if edge == inner { -SHADOW } else { SHADOW };
                edges.push(Edge::Circle {
                    cy: middle[1],
                    inner: (edge.min(edge + outwards) - 1.0).max(0.0),
                    outer: edge.max(edge + outwards) + 1.0,
                    clip,
                });
            }
            for turn in [slice.from, slice.to] {
                edges.push(Edge::ray(middle, turn, near, far, SHADOW + 1.0));
            }
        }
    }
    edges
}

/// Boxes and circles that hold the raised pieces and all their shadows.
fn shadows_of(raised: &[&Slice], dial: Dial) -> Vec<Edge> {
    let (cx, cy) = (f64::from(dial.width) / 2.0, f64::from(dial.height) / 2.0);
    let beyond = SHADOW + FALL + 1.0;
    raised
        .iter()
        .map(|slice| {
            let (inner, ends) = edges(slice, dial, 0.0);
            let (near, far) = ((inner - beyond).max(0.0), ends + beyond);
            let clip = around([cx, cy + FALL], slice, near, far);
            Edge::Circle { cy: cy + FALL, inner: near, outer: far, clip }
        })
        .collect()
}

/// The box a slice's shadow lies in, between the radii `near` and `far` around `middle`.
fn around([cx, cy]: [f64; 2], slice: &Slice, near: f64, far: f64) -> [f64; 4] {
    let pad = (SHADOW + 1.0) / near.max(SHADOW) / TAU;
    let (from, to) = (slice.from - pad, (slice.to + pad).min(slice.from - pad + 1.0));
    let steps = ((to - from) * 72.0).ceil().max(1.0);
    let mut clip = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for n in 0..=steps as u32 {
        let turn = (from + (to - from) * f64::from(n) / steps) * TAU;
        for radius in [near, far] {
            let (x, y) = (cx + radius * turn.sin(), cy - radius * turn.cos());
            clip = [clip[0].min(x), clip[1].min(y), clip[2].max(x), clip[3].max(y)];
        }
    }
    // the arc bulges a little between two steps
    let bulge = far * 0.001 + 1.0;
    [clip[0] - bulge, clip[1] - bulge, clip[2] + bulge, clip[3] + bulge]
}

/// The inner and outer radius of a slice.
fn edges(slice: &Slice, dial: Dial, down: f64) -> (f64, f64) {
    let inner = dial.middle + (f64::from(slice.ring) - down) * dial.ring;
    let [near, far] = slice.push.map(|p| f64::from(p) * dial.scale);
    (inner + near, inner + dial.ring - RING_GAP * dial.scale + far)
}

/// The colour a slice gives a pixel at `radius` and `turn`, and how solid, from 0 to 1.
fn covered(
    slice: &Slice,
    radius: f64,
    turn: f64,
    dial: Dial,
    window: Window,
) -> Option<([u8; 3], f64)> {
    let (inner, ends) = edges(slice, dial, window.down);
    // a ring on its way into the middle ends at the middle's edge
    let begins = inner.max(dial.middle);
    let across = (radius - begins + 0.5).clamp(0.0, 1.0) * (ends - radius + 0.5).clamp(0.0, 1.0);
    if across <= 0.0 {
        return None;
    }
    let wide = window.to - window.from;
    let from_edge = (turn - slice.from).min(slice.to - turn) / wide * TAU * radius;
    let whole = (slice.to - slice.from) / wide > 0.999_999;
    let along =
        if whole { 1.0 } else { (from_edge - PIECE_GAP * dial.scale / 2.0 + 0.5).clamp(0.0, 1.0) };
    Some((slice.colour, across * along))
}

/// How dark the raised pieces of one ring make a pixel that they don't cover.
fn shade(raised: &[&Slice], radius: f64, turn: f64, dial: Dial) -> f64 {
    let after = raised.partition_point(|s| s.from <= turn);
    let near = [after.checked_sub(1), Some(after)].into_iter().flatten();
    near.filter_map(|n| raised.get(n))
        .map(|s| {
            let (inner, ends) = edges(s, dial, 0.0);
            let across = (inner - radius).max(radius - ends).max(0.0);
            let along = (s.from - turn).max(turn - s.to).max(0.0) * TAU * radius;
            let away = across.hypot(along);
            let fade = (1.0 - away / SHADOW).clamp(0.0, 1.0);
            0.6 * fade * fade * f64::from(s.raised)
        })
        .fold(0.0, f64::max)
}

/// Slices ordered ring by ring and clockwise, found by their ring at once.
struct Rings<'a> {
    slices: Vec<&'a Slice>,
    /// Where each ring begins, and where the last ends.
    begins: Vec<usize>,
}

impl<'a> Rings<'a> {
    fn new(slices: Vec<&'a Slice>) -> Self {
        let rings = slices.last().map_or(0, |s| s.ring + 1);
        let begins = (0..=rings).map(|k| slices.partition_point(|s| s.ring < k)).collect();
        Self { slices, begins }
    }

    fn of(&self, ring: u32) -> &[&'a Slice] {
        let at = ring as usize;
        match self.begins.get(at..at + 2) {
            Some(&[from, to]) => &self.slices[from..to],
            _ => &[],
        }
    }

    fn under(&self, ring: u32, turn: f64) -> Option<&'a Slice> {
        let slices = self.of(ring);
        let after = slices.partition_point(|s| s.from <= turn);
        let slice = slices[..after].last()?;
        (turn < slice.to).then_some(*slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Piece, lay};

    fn slices(arcs: &[Arc], colour: [u8; 3]) -> Vec<Slice> {
        arcs.iter()
            .enumerate()
            .map(|(n, a)| {
                let id = n as u64;
                Slice {
                    id,
                    ring: a.ring,
                    from: a.from,
                    to: a.to,
                    colour,
                    push: [0.0; 2],
                    raised: 0.0,
                }
            })
            .collect()
    }

    /// Every pixel worked out on its own, which the runs must come to as well.
    fn each(slices: &[Slice], dial: Dial, window: Window) -> Vec<u8> {
        let layer = Layer::new(Scene { slices, window }, dial, Order::Rgba);
        let (cx, cy) = (f64::from(dial.width) / 2.0, f64::from(dial.height) / 2.0);
        (0..dial.height)
            .flat_map(|y| (0..dial.width).map(move |x| (f64::from(x), f64::from(y))))
            .flat_map(|(x, y)| layer.pixel(x + 0.5 - cx, y + 0.5 - cy, true))
            .collect()
    }

    #[test]
    fn a_run_of_one_colour_hides_nothing() {
        let mut seed = 7u64;
        let mut random = move |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for round in 0..40 {
            let mut slices = Vec::new();
            for ring in 0..LEVELS {
                let mut from = 0.0;
                while from < 1.0 {
                    let wide = [0.002, 0.03, 0.2, 0.7, 1.0][random(5) as usize];
                    let to = (from + wide * (random(100) + 1) as f64 / 100.0).min(1.0);
                    let lifted = random(12) == 0;
                    if random(5) > 0 {
                        slices.push(Slice {
                            id: 0,
                            ring,
                            from,
                            to,
                            colour: [random(256) as u8, 90, 200],
                            push: if lifted { [random(8) as f32, 8.0] } else { [0.0; 2] },
                            raised: if lifted { (random(10) + 1) as f32 / 10.0 } else { 0.0 },
                        });
                    }
                    from = to;
                }
            }
            let dial = Dial::fit(60 + random(300) as i32, 60 + random(300) as i32);
            let from = random(80) as f64 / 100.0;
            let to = from + (random(100) + 1) as f64 / 100.0 * (1.0 - from);
            let down = random(400) as f64 / 100.0;
            let window = if round % 2 == 0 { Window::WHOLE } else { Window { from, to, down } };
            let (runs, pixels) = (paint(&slices, dial, window), each(&slices, dial, window));
            let apart = runs.iter().zip(&pixels).position(|(a, b)| a != b);
            let at = apart.map(|n| (n as i32 / 4 % dial.width, n as i32 / 4 / dial.width));
            assert_eq!(at, None, "round {round}, {dial:?}, {window:?}");
        }
    }

    #[test]
    #[ignore = "a timing, for release builds"]
    fn frame_time() {
        let mut slices = Vec::new();
        for ring in 0..LEVELS {
            let n = 40 * (ring + 1);
            slices.extend((0..n).map(|i| Slice {
                id: u64::from(ring * 1000 + i),
                ring,
                from: f64::from(i) / f64::from(n),
                to: f64::from(i + 1) / f64::from(n),
                colour: [90, 20, 200],
                push: [0.0; 2],
                raised: 0.0,
            }));
        }
        // one piece stands out, as under the pointer: a quarter of the first ring
        let mut lit = slices.clone();
        lit.retain(|s| s.ring != 0 || s.from >= 0.25);
        lit.insert(0, Slice { to: 0.25, push: [13.0; 2], raised: 1.0, ..slices[0].clone() });
        for side in [700, 1000, 1400, 1500] {
            let dial = Dial::fit(side, side);
            let mut pixels = vec![0; (side * side * 4) as usize];
            let half = Window { from: 0.1, to: 0.6, down: 1.5 };
            let sets = [
                ("plain", &slices, Window::WHOLE),
                ("hover", &lit, Window::WHOLE),
                ("going in", &slices, half),
            ];
            for (name, set, window) in sets {
                let mut t: Vec<f64> = (0..60)
                    .map(|_| {
                        let at = std::time::Instant::now();
                        let scene = Scene { slices: set, window };
                        let stride = side as usize * 4;
                        let all = whole(dial);
                        paint_into(&mut pixels, stride, dial, Order::Bgra, scene, None, all);
                        at.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                t.sort_by(f64::total_cmp);
                println!(
                    "{side} px {name}: best {:.1} middle {:.1} slow {:.1} ms",
                    t[0], t[30], t[54]
                );
            }
        }
    }

    #[test]
    fn the_middle_and_the_corners_stay_open_and_a_lone_piece_has_no_seam() {
        let tree = Piece::folder("r", vec![Piece::file("a", 1)]);
        let arcs = lay(&tree);
        let dial = Dial::fit(200, 200);
        let pixels = paint(&slices(&arcs, [10, 20, 30]), dial, Window::WHOLE);
        let at = |x: usize, y: usize| pixels[(y * 200 + x) * 4 + 3];
        assert_eq!(at(100, 100), 0);
        assert_eq!(at(1, 1), 0);
        let y = 100 - (dial.middle + dial.ring / 2.0) as usize;
        assert_eq!((at(99, y), at(100, y)), (255, 255), "the top, where the turn begins");
        assert_eq!(dial.at(100.0, y as f64).map(|(ring, _)| ring), Some(0));
        assert_eq!(dial.at(100.0, 100.0), None);
    }

    #[test]
    fn a_glide_ends_on_the_picture_of_the_folder_it_went_into() {
        let file = |n: &str, size| Piece::file(n, size);
        let inner = Piece::folder("in", vec![file("a", 5), file("b", 3), file("c", 2)]);
        let tree = Piece::folder("r", vec![file("big", 17), inner.clone()]);
        let (old, new) = (lay(&tree), lay(&inner));
        let into = old.iter().find(|a| a.path == [1]).unwrap();
        let dial = Dial::fit(300, 300);
        let colour = |arcs: &[Arc]| slices(arcs, [9, 9, 9]);
        let end = paint(&colour(&old), dial, Window::towards(into, 1.0));
        let there = paint(&colour(&new), dial, Window::WHOLE);
        let apart = end.iter().zip(&there).filter(|(a, b)| a.abs_diff(**b) > 2).count();
        assert_eq!(apart, 0);
        let start = paint(&colour(&old), dial, Window::towards(into, 0.0));
        assert_eq!(start, paint(&colour(&old), dial, Window::WHOLE));
        assert_ne!(start, end);
    }

    #[test]
    fn a_raised_piece_reaches_beyond_its_ring_and_casts_a_shadow() {
        let dial = Dial::fit(400, 400);
        let slice = |push, raised| Slice {
            id: 0,
            ring: 3,
            from: 0.0,
            to: 1.0,
            colour: [10, 20, 30],
            push: [0.0, push],
            raised,
        };
        let pixel = |slices: &[Slice], out: f64| {
            let pixels = paint(slices, dial, Window::WHOLE);
            let y = 200 - (dial.outer() + out) as usize;
            pixels[(y * 400 + 200) * 4..][..4].to_vec()
        };
        assert_eq!(pixel(&[slice(0.0, 0.0)], 4.0)[3], 0);
        assert_eq!(pixel(&[slice(8.0, 1.0)], 3.0), [10, 20, 30, 255]);
        let shadow = pixel(&[slice(8.0, 1.0)], 11.0);
        assert!(shadow[3] > 0 && shadow[..3] == [0, 0, 0], "{shadow:?}");
    }
}
