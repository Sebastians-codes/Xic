//! The outline of a piece of a picture, fitted to what is seen there: each pixel has as much of it as
//! its colour tells. The piece is only known roughly, by pixels that may be several of the picture
//! wide; what lies along its edge is asked again in all of them. Pure.

use crate::draw::in_rows_of;
use crate::mask::Bits;
use crate::pixels::word;
use crate::view::At;
use crate::wand::{Sight, beside};

/// How far from the rough edge the real one may be, and how far around a pixel is looked to tell what
/// is on both sides of it.
const BAND: usize = 3;
const AROUND: usize = 3;
/// How far from it there may be a gap that it closed, or a strand that it left out: this part of the
/// picture, and never more than so many pixels.
const PART: usize = 42;
const FARTHEST: usize = 32;
/// Into how many squares that is cut, each of which has one colour on each side.
const CUTS: usize = 4;
/// How many colours are asked of a side at the most, and how far apart they are at least.
const MANY: usize = 16;
const OTHER: f32 = 0.05 * 0.05;
/// How far a colour may be from what explains it, and how much less is believed of one that lies right
/// at the rough edge, and of one that is far away.
const OFF: f32 = 0.03 * 0.03;
const SHALLOW: f32 = 12.0;
const AWAY: f32 = 1.5;
/// How much is believed of the rough edge: the further from it the more.
const ROUGH: f32 = 1.0;
/// From how badly two colours explain one they say nothing any more.
const BADLY: f32 = 9.2;
/// What part of a picture is near to an edge in it, and at how many places to each side one looks there.
const NEARBY: f32 = 60.0;
const LOOKS: usize = 4;
/// How little two colours differ that tell nothing about the side they are on.
const SAME: f32 = 0.01 * 0.01;
/// How much sharper it is made than it is found.
const SHARP: f32 = 1.2;

/// By how much of each colour a pixel is in, and what comes on top.
type Share = [f32; 4];

fn rgb(pixel: u32) -> [f32; 3] {
    let [_, r, g, b] = pixel.to_be_bytes();
    [r, g, b].map(|part| f32::from(part) / 255.0)
}

/// What solves `of · x = to`, where `of` is the same both ways and has more than nothing in it.
fn solved([[a, b, c], [_, d, e], [_, _, f]]: [[f32; 3]; 3], [x, y, z]: [f32; 3]) -> [f32; 3] {
    let (aa, bb, cc) = (d * f - e * e, c * e - b * f, b * e - c * d);
    let (dd, ee, ff) = (a * f - c * c, b * c - a * e, a * d - b * b);
    let all = a * aa + b * bb + c * cc;
    [
        (aa * x + bb * y + cc * z) / all,
        (bb * x + dd * y + ee * z) / all,
        (cc * x + ee * y + ff * z) / all,
    ]
}

/// How far it is from each pixel to the other side of an edge, up to `far`.
fn deep(is_in: &[bool], w: usize, far: usize) -> Vec<f32> {
    let (h, far) = (is_in.len() / w, far as f32);
    let mut out = vec![far; is_in.len()];
    let over = [(-1, 0, 1.0), (0, -1, 1.0), (-1, -1, 1.4), (1, -1, 1.4)];
    for (back, sign) in [(false, 1), (true, -1)] {
        for nth in 0..is_in.len() {
            let nth = if back { is_in.len() - 1 - nth } else { nth };
            let (x, y) = ((nth % w) as isize, (nth / w) as isize);
            for (across, down, step) in over {
                let (x, y) = (x + across * sign, y + down * sign);
                if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                    continue;
                }
                let other = y as usize * w + x as usize;
                let to = if is_in[other] == is_in[nth] { out[other] + step } else { step };
                out[nth] = out[nth].min(to);
            }
        }
    }
    out
}

/// A colour that is on one side, and how far from the edge that is, or how little it is believed.
type Seen = ([f32; 3], f32);

/// What is on each side of a rough edge, in squares.
struct Sides {
    wide: usize,
    w: usize,
    h: usize,
    /// Of each square what is in, and what is not, with how far from the edge that is.
    of: Vec<[Option<Seen>; 2]>,
    far: f32,
}

impl Sides {
    fn new(pixels: &[u32], is_in: &[bool], deep: &[f32], w: usize, far: usize) -> Self {
        let (h, wide) = (is_in.len() / w, (far / CUTS).max(2));
        let size = [w.div_ceil(wide), h.div_ceil(wide)];
        let mut of = vec![[None; 2]; size[0] * size[1]];
        in_rows_of(&mut of, size[0], wide * wide, |first, part| {
            for (nth, out) in part.iter_mut().enumerate() {
                let (x, y) = (nth % size[0] * wide, (first + nth / size[0]) * wide);
                let mut sums = [([0.0f32; 3], 0.0f32, 0.0f32); 2];
                for y in y..(y + wide).min(h) {
                    for at in y * w + x..y * w + (x + wide).min(w) {
                        if pixels[at] >> 24 == 0 {
                            continue;
                        }
                        let (sum, all, far) = &mut sums[usize::from(!is_in[at])];
                        let (color, much) = (rgb(pixels[at]), deep[at]);
                        (0..3).for_each(|n| sum[n] += color[n] * much);
                        *all += much;
                        *far = far.max(much);
                    }
                }
                *out = sums
                    .map(|(sum, all, far)| (all > 0.0).then(|| (sum.map(|part| part / all), far)));
            }
        });
        Self { wide, w: size[0], h: size[1], of, far: far as f32 }
    }

    /// The colours there are on a side around a square, those first that are believed the most.
    fn around(&self, x: usize, y: usize, side: usize) -> Vec<Seen> {
        let far = CUTS + 2;
        let mut all: Vec<Seen> = Vec::new();
        for down in y.saturating_sub(far)..(y + far + 1).min(self.h) {
            for across in x.saturating_sub(far)..(x + far + 1).min(self.w) {
                let Some((color, deep)) = self.of[down * self.w + across][side] else {
                    continue;
                };
                let off = [across.abs_diff(x), down.abs_diff(y)].map(|off| off as f32 / far as f32);
                let shallow = 1.0 - (deep / self.far).min(1.0);
                let less = SHALLOW * shallow * shallow + AWAY * (off[0] * off[0] + off[1] * off[1]);
                all.push((color, less));
            }
        }
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        // like ones are one, and the more of them there are the more it is believed
        let mut few: Vec<Seen> = Vec::new();
        let mut whole = 1e-6;
        for (color, less) in all {
            let much = (-less).exp();
            whole += much;
            match few.iter_mut().find(|(other, _)| apart(*other, color) < OTHER) {
                Some((_, all)) => *all += much,
                None => few.push((color, much)),
            }
        }
        few.sort_by(|a, b| b.1.total_cmp(&a.1));
        few.truncate(MANY);
        few.iter().map(|(color, much)| (*color, -(much / whole).ln())).collect()
    }
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|n| (a[n] - b[n]) * (a[n] - b[n])).sum()
}

/// Two colours, one of each side, and the way from the outer to the inner.
struct Pair {
    outer: [f32; 3],
    way: [f32; 3],
    long: f32,
    less: [f32; 2],
}

fn pairs(ins: &[Seen], outs: &[Seen]) -> Vec<Pair> {
    let all = ins.iter().flat_map(|inner| outs.iter().map(move |outer| (inner, outer)));
    let pair = |((inner, less_in), (outer, less_out)): (&Seen, &Seen)| {
        let way: [f32; 3] = std::array::from_fn(|n| inner[n] - outer[n]);
        let long = way.iter().map(|part| part * part).sum::<f32>().max(1e-6);
        Pair { outer: *outer, way, long, less: [*less_in, *less_out] }
    };
    all.map(pair).collect()
}

/// How much of a colour is of what is in, by those that explain it best. Where they don't agree, or
/// where none does, it stays as it `was`, and that costs as much as `held` to leave.
fn explained(color: [f32; 3], pairs: &[Pair], was: f32, held: f32) -> f32 {
    let (mut sum, mut with, mut squares) = (0.0f32, 0.0f32, 0.0f32);
    for Pair { outer, way, long, less } in pairs {
        let along: f32 = (0..3).map(|n| (color[n] - outer[n]) * way[n]).sum();
        let much = (along / long).clamp(0.0, 1.0);
        let met = std::array::from_fn(|n| outer[n] + way[n] * much);
        let less = much * less[0] + (1.0 - much) * less[1] + (much - was).abs() * held;
        let badly = apart(color, met) / OFF + less;
        if badly < BADLY * 2.0 {
            let fits = (-badly).exp();
            sum += fits;
            with += fits * much;
            squares += fits * much * much;
        }
    }
    if sum == 0.0 {
        return was;
    }
    let much = with / sum;
    let unsure = (squares / sum - much * much).max(0.0) * 4.0;
    let sure = (1.0 - unsure).max(0.0) * sum / (sum + (-BADLY).exp());
    much * sure + was * (1.0 - sure)
}

/// How much of each pixel is in as far as the colours on both sides tell, up to `far` from a rough
/// edge. What lies apart from its side stays as it was: an eye is part of a face also where it has the
/// colour of what is behind it.
fn told(pixels: &[u32], is_in: &[bool], w: usize, far: usize) -> Vec<f32> {
    let deep = deep(is_in, w, far);
    let sides = Sides::new(pixels, is_in, &deep, w, far);
    let was = |nth: usize| if is_in[nth] { 1.0 } else { 0.0 };
    let mut out: Vec<f32> = (0..is_in.len()).map(was).collect();
    in_rows_of(&mut out, w * sides.wide, 40, |first, part| {
        for (row, lines) in part.chunks_mut(w * sides.wide).enumerate() {
            let y = first + row;
            for x in 0..sides.w {
                let (left, top) = (x * sides.wide, y * sides.wide);
                let right = (left + sides.wide).min(w);
                let rows = 0..lines.len() / w;
                let mut all = rows.flat_map(|down| (left..right).map(move |x| (down, x)));
                let is_near = |(down, x): (usize, usize)| deep[(top + down) * w + x] < far as f32;
                if !all.clone().any(is_near) {
                    continue;
                }
                let (ins, outs) = (sides.around(x, y, 0), sides.around(x, y, 1));
                let pairs = pairs(&ins, &outs);
                if pairs.is_empty() {
                    continue;
                }
                for (down, x) in all.by_ref() {
                    let at = (top + down) * w + x;
                    if deep[at] < far as f32 && pixels[at] >> 24 > 0 {
                        let held = ROUGH * (1.0 + deep[at] / far as f32);
                        lines[down * w + x] = explained(rgb(pixels[at]), &pairs, was(at), held);
                    }
                }
            }
        }
    });
    // what changes sides has to hang together with the side it comes to
    let mut is_met: Vec<bool> = (0..out.len()).map(|nth| (out[nth] >= 0.5) == is_in[nth]).collect();
    let mut next: Vec<usize> = (0..out.len()).filter(|nth| is_met[*nth]).collect();
    while let Some(nth) = next.pop() {
        for other in beside(nth, w, out.len()) {
            if !is_met[other] && (out[other] >= 0.5) == (out[nth] >= 0.5) {
                is_met[other] = true;
                next.push(other);
            }
        }
    }
    for (nth, out) in out.iter_mut().enumerate() {
        if !is_met[nth] {
            *out = was(nth);
        }
    }
    out
}

struct Rim<'a> {
    w: usize,
    h: usize,
    pixels: &'a [u32],
    /// How much of each pixel is in as far as is known.
    much: &'a [f32],
    /// Which of those that are looked at each pixel is, if any.
    nth: Vec<u32>,
}

const NONE: u32 = u32::MAX;

impl Rim<'_> {
    fn around(&self, nth: usize) -> impl Iterator<Item = usize> {
        let ([x, y], [w, h]) = ([nth % self.w, nth / self.w], [self.w, self.h]);
        let rows = y.saturating_sub(AROUND)..(y + AROUND + 1).min(h);
        let (from, to) = (x.saturating_sub(AROUND), (x + AROUND + 1).min(w));
        rows.flat_map(move |y| y * w + from..y * w + to)
    }

    /// How the colours around a pixel tell what is in from what is not.
    fn tells(&self, nth: usize) -> Share {
        let (mut many, mut has) = (0.0f32, 0.0f32);
        let (mut mean, mut with, mut both) = ([0.0f32; 3], [0.0f32; 3], [[0.0f32; 3]; 3]);
        for at in self.around(nth) {
            let (color, is_in) = (rgb(self.pixels[at]), self.much[at]);
            many += 1.0;
            has += is_in;
            for a in 0..3 {
                mean[a] += color[a];
                with[a] += color[a] * is_in;
                (a..3).for_each(|b| both[a][b] += color[a] * color[b]);
            }
        }
        if has <= 0.0 || has >= many {
            return [0.0, 0.0, 0.0, has / many];
        }
        let (mean, has) = (mean.map(|part| part / many), has / many);
        for a in 0..3 {
            with[a] = with[a] / many - mean[a] * has;
            (a..3).for_each(|b| both[a][b] = both[a][b] / many - mean[a] * mean[b]);
            both[a][a] += SAME;
        }
        let of = solved(both, with);
        [of[0], of[1], of[2], has - (0..3).map(|a| of[a] * mean[a]).sum::<f32>()]
    }

    /// The same as all of those around it have it.
    fn agreed(&self, nth: usize, tells: &[Share]) -> Share {
        let (mut sum, mut many) = ([0.0; 4], 0.0);
        for at in self.around(nth) {
            let of = match self.nth[at] {
                NONE => [0.0, 0.0, 0.0, self.much[at]],
                nth => tells[nth as usize],
            };
            many += 1.0;
            (0..4).for_each(|part| sum[part] += of[part]);
        }
        sum.map(|part| part / many)
    }
}

/// What is between two corners.
fn part<T: Copy>(of: &[T], w: usize, from: [usize; 2], to: [usize; 2]) -> Vec<T> {
    (from[1]..to[1]).flat_map(|y| &of[y * w + from[0]..y * w + to[0]]).copied().collect()
}

/// Those up to `far` beside an edge, to each side.
pub fn along_edge(is_in: &[bool], w: usize, far: usize) -> Vec<bool> {
    let h = is_in.len() / w;
    let mut out = vec![false; is_in.len()];
    for (nth, own) in is_in.iter().enumerate() {
        let (x, y) = (nth % w, nth / w);
        let is_edge = x + 1 < w && is_in[nth + 1] != *own || y + 1 < h && is_in[nth + w] != *own;
        if is_edge {
            for y in y.saturating_sub(far)..(y + far + 1).min(h) {
                out[y * w + x.saturating_sub(far)..y * w + (x + far + 1).min(w)].fill(true);
            }
        }
    }
    out
}

/// A piece of what the wand sees, and where its first pixel is in the picture. `None` if it is nothing.
pub fn fitted(sight: &Sight, is_in: &[bool]) -> Option<(Bits, At)> {
    let (w, h) = (sight.w, sight.h);
    let spread;
    let is_in = match (0..w * h).all(|nth| sight.is_there(nth)) {
        true => is_in,
        // up to where there is nothing it has all of what is there, however little that may be
        false => {
            let near = along_edge(is_in, w, 2);
            let has = |nth: usize| is_in[nth] || near[nth] && !sight.is_there(nth);
            spread = (0..w * h).map(has).collect::<Vec<_>>();
            &spread
        }
    };
    let rows = |y: &usize| is_in[y * w..][..w].iter().any(|is_in| *is_in);
    let (top, foot) = ((0..h).find(rows)?, (0..h).rfind(rows)? + 1);
    let (mut left, mut right) = (w, 0);
    for row in is_in[top * w..foot * w].chunks_exact(w) {
        left = left.min(row.iter().position(|is_in| *is_in).unwrap_or(w));
        right = right.max(row.iter().rposition(|is_in| *is_in).map_or(0, |last| last + 1));
    }
    let far = (w.max(h) / PART).clamp(BAND, FARTHEST);
    let (left, top) = (left.saturating_sub(far), top.saturating_sub(far));
    let (right, foot) = ((right + far).min(w), (foot + far).min(h));

    let (whole, fine) = sight.of.whole();
    let many = (sight.wide / fine).round().max(1.0) as usize;
    let size = [(right * many).min(whole.w) - left * many, (foot * many).min(whole.h) - top * many];
    let at = [left, top].map(|at| (at * many) as f32 * fine);

    // from here on only what is around it: that is all that tells something
    let from = [left, top].map(|at| at.saturating_sub(far * 2));
    let to = [(right + far * 2).min(w), (foot + far * 2).min(h)];
    let (rough, _) = sight.of.up_to(w.max(h));
    let (pixels, is_in) = (part(&rough.of, w, from, to), &*part(is_in, w, from, to));
    let [w, h] = [0, 1].map(|side| to[side] - from[side]);
    let [left, top] = [left - from[0], top - from[1]];
    let fine_at =
        |x: usize, y: usize| whole.of[(from[1] * many + y) * whole.w + from[0] * many + x];

    let near = along_edge(is_in, w, far + AROUND);
    // once more from where that had it: each side has less of the other now
    let first = told(&pixels, is_in, w, far);
    let first: Vec<bool> = first.iter().map(|much| *much >= 0.5).collect();
    let much = told(&pixels, &first, w, (far / 2).max(BAND));
    let mut rim = Rim { w, h, pixels: &pixels, much: &much, nth: vec![NONE; w * h] };
    let list: Vec<usize> = (0..w * h).filter(|nth| near[*nth]).collect();
    list.iter().zip(0..).for_each(|(at, nth)| rim.nth[*at] = nth);
    let mut tells = vec![[0.0; 4]; list.len()];
    in_rows_of(&mut tells, 1, 40, |first, part| {
        part.iter_mut().zip(&list[first..]).for_each(|(out, nth)| *out = rim.tells(*nth));
    });
    let mut agreed = vec![[0.0; 4]; list.len()];
    in_rows_of(&mut agreed, 1, 20, |first, part| {
        let of = part.iter_mut().zip(&list[first..]);
        of.for_each(|(out, nth)| *out = rim.agreed(*nth, &tells));
    });

    let band = along_edge(is_in, w, far);
    let mut of = vec![0u8; size[0] * size[1]];
    let share = |x: usize, y: usize| match rim.nth[y * w + x] {
        NONE => [0.0, 0.0, 0.0, if is_in[y * w + x] { 1.0 } else { 0.0 }],
        nth => agreed[nth as usize],
    };
    in_rows_of(&mut of, size[0], 1, |first, part| {
        for (row, line) in part.chunks_exact_mut(size[0]).enumerate() {
            let y = top * many + first + row;
            for (cell, parts) in line.chunks_mut(many).enumerate() {
                let at = (y / many) * w + left + cell;
                if !band[at] {
                    parts.fill(if is_in[at] { 255 } else { 0 });
                    continue;
                }
                for (nth, out) in parts.iter_mut().enumerate() {
                    let x = (left + cell) * many + nth;
                    let of = match many {
                        1 => share(x, y),
                        _ => between([x, y], many, [w, h], &share),
                    };
                    let color = rgb(fine_at(x, y));
                    let much = (0..3).map(|part| of[part] * color[part]).sum::<f32>() + of[3];
                    *out = (((much - 0.5) * SHARP + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                }
            }
        }
    });
    Some((Bits { w: size[0], h: size[1], of }, at))
}

/// What the four rough pixels around a fine one have, the nearer the more.
fn between(
    at: [usize; 2],
    many: usize,
    size: [usize; 2],
    share: &impl Fn(usize, usize) -> Share,
) -> Share {
    let off = at.map(|at| ((at as f32 + 0.5) / many as f32 - 0.5).max(0.0));
    let [x, y] = off.map(|off| off as usize);
    let [over, down] = [off[0] - x as f32, off[1] - y as f32];
    let [right, below] = [(x + 1).min(size[0] - 1), (y + 1).min(size[1] - 1)];
    let four = [share(x, y), share(right, y), share(x, below), share(right, below)];
    std::array::from_fn(|part| {
        let row = |a: usize| four[a][part] * (1.0 - over) + four[a + 1][part] * over;
        row(0) * (1.0 - down) + row(2) * down
    })
}

/// How far around a pixel at an edge is looked for what is surely of one side: this part of a picture that
/// large, in pixels of the one that is seen at some scale.
pub fn around([w, h]: At, scale: f32) -> f32 {
    ((w.max(h) / NEARBY).clamp(5.0, 24.0) * scale).clamp(2.0, 60.0)
}

/// Gives each pixel at an edge the colour of what is in alone. As it was seen it has as much of what is
/// behind as the edge lets through there, and would take that along to wherever it is laid. `edge` is how
/// much of each is in.
pub fn freed(pixels: &mut [u32], edge: &[u8], w: usize, far: f32) {
    let h = pixels.len() / w.max(1);
    let list: Vec<usize> = (0..pixels.len())
        .filter(|nth| (1..255).contains(&edge[*nth]) && pixels[*nth] >> 24 > 0)
        .collect();
    let steps = (far.ceil() as usize).min(LOOKS) as isize;
    let places: Vec<(isize, isize, f32)> = (-steps..=steps)
        .flat_map(|y| (-steps..=steps).map(move |x| (x, y)))
        .map(|(x, y)| {
            let [x, y] = [x, y].map(|v| v as f32 / steps as f32);
            let near = (-2.0 * (x * x + y * y)).exp();
            ((x * far).round() as isize, (y * far).round() as isize, near)
        })
        .collect();
    let free = |nth: usize| {
        let (x, y) = ((nth % w) as isize, (nth / w) as isize);
        let mut sides = [([0.0f32; 3], 0.0f32); 2];
        for (across, down, near) in &places {
            let (x, y) = (x + across, y + down);
            if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
                continue;
            }
            let at = y as usize * w + x as usize;
            let there = (pixels[at] >> 24) as f32 / 255.0 * near;
            let (color, own) = (rgb(pixels[at]), f32::from(edge[at]) / 255.0);
            for (side, much) in sides.iter_mut().zip([own, 1.0 - own]) {
                // what is surely of one side counts, and the rest only where there is nothing else
                let much = (much * much * much * much) * there;
                side.1 += much;
                (0..3).for_each(|n| side.0[n] += color[n] * much);
            }
        }
        let [inner, outer] = sides;
        if inner.1 < 1e-3 || outer.1 < 1e-3 {
            return pixels[nth];
        }
        let (own, color) = (f32::from(edge[nth]) / 255.0, rgb(pixels[nth]));
        let out = [0, 1, 2].map(|n| {
            let [inner, outer] = [inner, outer].map(|(sum, all)| sum[n] / all);
            let off = color[n] - own * inner - (1.0 - own) * outer;
            ((inner + own * off).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        });
        word(out, pixels[nth].to_be_bytes()[0])
    };
    let mut out = vec![0u32; list.len()];
    in_rows_of(&mut out, 1, places.len(), |first, part| {
        part.iter_mut().zip(&list[first..]).for_each(|(out, nth)| *out = free(*nth));
    });
    list.iter().zip(out).for_each(|(nth, out)| pixels[*nth] = out);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::base::Base;
    use crate::mask::Map;
    use crate::pixels::{Pixels, word};

    /// A disc on another ground, drawn as a camera has it: along its edge there is some of both.
    fn disc(w: usize, middle: f32, round: f32) -> (Sight, impl Fn(usize, usize) -> f32) {
        let much = move |x: usize, y: usize| {
            let far = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle);
            (round + 1.0 - far).clamp(0.0, 2.0) / 2.0
        };
        let (on, below) = ([220.0, 90.0, 40.0], [30.0, 70.0, 140.0]);
        let pixel = |nth: usize| {
            let much = much(nth % w, nth / w);
            word([0, 1, 2].map(|n| (on[n] * much + below[n] * (1.0 - much)) as u8), 255)
        };
        let of = (0..w * w).map(pixel).collect();
        (Sight::new(Arc::new(Base::new(Pixels { w, h: w, of })), Map::SAME), much)
    }

    /// How far off it is at the most, where what is known of it is only rough.
    fn off(w: usize, middle: f32, round: f32) -> f32 {
        let (sight, much) = disc(w, middle, round);
        // a little too large on one side, and a little too small on the other
        let rough = |nth: usize| {
            let [x, y] = [nth % sight.w, nth / sight.w].map(|v| (v as f32 + 0.5) * sight.wide);
            (x - middle - sight.wide).hypot(y - middle) < round
        };
        let is_in: Vec<bool> = (0..sight.w * sight.h).map(rough).collect();
        let (bits, at) = fitted(&sight, &is_in).unwrap();
        let [left, top] = at.map(|at| at as usize);
        let mut most = 0.0f32;
        for (y, x) in (0..w).flat_map(|y| (0..w).map(move |x| (y, x))) {
            let is_out = x < left || y < top || x >= left + bits.w || y >= top + bits.h;
            let has = match is_out {
                true => 0.0,
                false => f32::from(bits.of[(y - top) * bits.w + x - left]) / 255.0,
            };
            most = most.max((has - much(x, y)).abs());
        }
        most
    }

    #[test]
    fn an_edge_is_as_soft_as_it_is_seen_to_be() {
        let off = off(200, 97.0, 60.0);
        assert!(off < 0.45, "{off}");
    }

    #[test]
    fn it_is_as_fine_as_the_picture_and_not_as_what_is_seen_of_it() {
        // half of its pixels to each side are all the wand has of it
        let (sight, _) = disc(2400, 1100.0, 700.0);
        assert!(sight.w < 2400);
        let off = off(2400, 1100.0, 700.0);
        assert!(off < 0.5, "{off}");
    }

    #[test]
    fn what_shows_between_two_strands_is_not_in() {
        // a comb on two grounds, of which only the whole outline is known, and a hole of the ground's
        // colour that is no gap, as it is closed on all sides
        let is_in = |x: usize, y: usize| match (x, y) {
            (60..240, 120..260) => x.abs_diff(150) > 3 || y.abs_diff(140) > 3,
            (60..240, 114..120) => x % 9 < 4,
            _ => false,
        };
        let w = 300;
        let pixel = |nth: usize| {
            let (x, y) = (nth % w, nth / w);
            let by = ((nth * 7919) ^ (nth >> 3)) % 15;
            let of = match (is_in(x, y), x < 150) {
                (true, _) => [190, 140, 70],
                (_, true) => [60, 120, 50],
                _ => [40, 60, 110],
            };
            word(of.map(|part: u8| part + by as u8), 255)
        };
        let of = (0..w * w).map(pixel).collect();
        let sight = Sight::new(Arc::new(Base::new(Pixels { w, h: w, of })), Map::SAME);
        let rough = |nth: usize| (60..240).contains(&(nth % w)) && (114..260).contains(&(nth / w));
        let (bits, at) = fitted(&sight, &(0..w * w).map(rough).collect::<Vec<_>>()).unwrap();
        let [left, top] = at.map(|at| at as usize);
        let at = |x: usize, y: usize| bits.of[(y - top) * bits.w + x - left];
        let teeth = (114..119).flat_map(|y| (62..238).map(move |x| (x, y)));
        let wrong = teeth.filter(|(x, y)| (at(*x, *y) > 127) != is_in(*x, *y)).count();
        assert!(wrong < 20, "{wrong}");
        assert!(at(150, 140) > 200, "the hole is a part of it: {}", at(150, 140));
    }

    #[test]
    fn what_is_taken_out_leaves_the_colours_behind_it_there() {
        let (sight, much) = disc(200, 97.0, 60.0);
        let edge: Vec<u8> =
            (0..200 * 200).map(|nth| (much(nth % 200, nth / 200) * 255.0) as u8).collect();
        let was = sight.of.whole().0.of.clone();
        let mut of = was.clone();
        freed(&mut of, &edge, 200, 8.0);
        for nth in (0..of.len()).filter(|nth| edge[*nth] > 40) {
            let [_, r, _, b] = of[nth].to_be_bytes();
            assert!(r > 195 && b < 66, "{nth}: {:?}", of[nth].to_be_bytes());
        }
        let is_same = |nth: usize| (1..255).contains(&edge[nth]) || of[nth] == was[nth];
        assert!((0..of.len()).all(is_same), "only the edge is another");
    }

    #[test]
    fn nothing_has_no_outline_and_all_has_all() {
        let (sight, _) = disc(60, 30.0, 20.0);
        assert!(fitted(&sight, &vec![false; 3600]).is_none());
        let (bits, at) = fitted(&sight, &vec![true; 3600]).unwrap();
        assert!(at == [0.0; 2] && bits.w == 60 && bits.of.iter().all(|of| *of == 255));
    }
}
