//! Where the graph's dots lie. A folder's files lie close around it in a round patch, the large
//! branches of it around that patch, each as near as there is room, and so on down. Nothing lies
//! on anything else, and no line that is drawn crosses a dot it does not end at.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// More than this around one folder lie packed in ring upon ring, and no more branches than
/// this stand around the patch.
const CROWD: usize = 16;
/// The ways round a folder that are tried for a branch.
const WAYS: usize = 48;
/// A branch of so many dots is told apart from the circle around it by more circles of its own:
/// one circle around a lopsided branch is mostly empty, and branch in branch it adds up.
const SHAPED: [(usize, usize); 2] = [(1_500, 8), (100, 4)];

#[derive(Clone, Copy, Debug)]
pub struct Node {
    /// The one that holds it, which comes before it; the first holds itself.
    pub parent: u32,
    pub radius: f32,
    /// The way a branch of the first is asked to stand.
    pub toward: Option<f32>,
}

/// The circle around a dot and all that lies in it, its middle straight on from the dot.
#[derive(Clone, Copy, Default)]
struct Round {
    on: f32,
    radius: f32,
}

/// A circle: its middle and how far it reaches.
type Circle = ([f32; 2], f32);

/// The places, the first at the origin, and whether the line to each crosses no other: of what is
/// packed around a folder that is so for the innermost ring only.
pub struct Packed {
    pub at: Vec<[f32; 2]>,
    pub lined: Vec<bool>,
    /// Which lie packed among many, or hold such a crowd: drawn smaller than their places, so
    /// that there is dark between them however far off one looks.
    pub crowded: Vec<bool>,
}

/// The place of every dot, with `gap` left between them. The whole is made about `aspect` times
/// as wide as it is high.
pub fn pack(nodes: &[Node], gap: f32, aspect: f32) -> Packed {
    let mut lined = vec![true; nodes.len()];
    let mut packed = vec![false; nodes.len()];
    let mut holds = vec![false; nodes.len()];
    let mut below = vec![Vec::new(); nodes.len()];
    for (n, node) in nodes.iter().enumerate().skip(1) {
        below[node.parent as usize].push(n);
    }
    let mut rounds = vec![Round::default(); nodes.len()];
    // the circles a branch takes up, seen from its dot; none stands for the one round it
    let mut shapes: Vec<Vec<Circle>> = vec![Vec::new(); nodes.len()];
    let mut dots = vec![1usize; nodes.len()];
    for n in (1..nodes.len()).rev() {
        dots[nodes[n].parent as usize] += dots[n];
    }
    // where each one is seen from what holds it, which looks away from its own holder
    let mut from = vec![[0.0f32; 2]; nodes.len()];
    for n in (0..nodes.len()).rev() {
        let own = nodes[n].radius;
        if below[n].is_empty() {
            rounds[n] = Round { on: 0.0, radius: own };
            continue;
        }
        let keep = own + gap * 1.5;
        let mut branches: Vec<usize> = below[n]
            .iter()
            .copied()
            .filter(|&c| !below[c].is_empty() || nodes[c].toward.is_some())
            .collect();
        branches.sort_by(|&a, &b| rounds[b].radius.total_cmp(&rounds[a].radius));
        branches.truncate(CROWD);
        let mut near: Vec<usize> = below[n].clone();
        let mut stands = branches.clone();
        stands.sort_unstable();
        near.retain(|c| stands.binary_search(c).is_err());
        // the files innermost, then the small folders, each the largest first
        near.sort_by(|&a, &b| {
            let folder = |c: usize| !below[c].is_empty();
            folder(a).cmp(&folder(b)).then(rounds[b].radius.total_cmp(&rounds[a].radius))
        });
        if near.len() > CROWD {
            holds[n] = true;
            near.iter().for_each(|&c| packed[c] = true);
        }
        // the line from the folder's own folder comes in from behind
        let back = (n != 0).then_some(PI);
        let around_it = |lines: &[f32], from: &mut [[f32; 2]], lined: &mut [bool]| {
            if near.len() > CROWD {
                disc(&rounds, &near, keep, gap, lines, from, lined)
            } else {
                circle(&rounds, &near, keep, gap, lines, from)
            }
        };
        // once to see how far the patch reaches and which ways the branches go, then again
        // with the ways of their lines left open in it
        let mut lines: Vec<f32> = back.into_iter().collect();
        let inner = around_it(&lines, &mut from, &mut lined);
        let ways = if n == 0 { aspect.clamp(0.6, 1.8) } else { 1.0 };
        let room = Room { gap, aspect: ways, back: back.is_some() };
        for &c in &branches {
            if shapes[c].is_empty() {
                shapes[c] = vec![([rounds[c].on, 0.0], rounds[c].radius)];
            }
        }
        let mut placed = Placed::default();
        let angles: Vec<f32> = branches
            .iter()
            .map(|&c| room.place(&mut placed, inner, &shapes[c], rounds[c].on, nodes[c].toward).0)
            .collect();
        lines.extend(&angles);
        let inner =
            if branches.is_empty() { inner } else { around_it(&lines, &mut from, &mut lined) };
        let mut all = vec![([0.0; 2], own)];
        for &c in &near {
            let ([x, y], Round { on, radius }) = (from[c], rounds[c]);
            let (sin, cos) = y.atan2(x).sin_cos();
            // `from` is where its circle is, so far; its dot lies short of that
            from[c] = [x - on * cos, y - on * sin];
            all.push(([x, y], radius));
        }
        placed = Placed::default();
        let mut shape = vec![([0.0; 2], inner)];
        for (&c, &angle) in branches.iter().zip(&angles) {
            let parts = std::mem::take(&mut shapes[c]);
            let (angle, far, clear) =
                room.place(&mut placed, inner, &parts, rounds[c].on, Some(angle));
            let (sin, cos) = angle.sin_cos();
            from[c] = [far * cos, far * sin];
            lined[c] = clear;
            for &([x, y], radius) in &parts {
                let circle =
                    ([from[c][0] + x * cos - y * sin, from[c][1] + x * sin + y * cos], radius);
                shape.push(circle);
                all.push(circle);
            }
        }
        rounds[n] = around(&all);
        let kept = SHAPED.iter().find(|&&(least, _)| dots[n] >= least);
        if let Some(&(_, most)) = kept.filter(|_| !branches.is_empty()) {
            merge(&mut shape, most);
            shapes[n] = shape;
        }
    }
    let mut at = vec![[0.0f32; 2]; nodes.len()];
    let mut heading = vec![0.0f32; nodes.len()];
    for n in 1..nodes.len() {
        let parent = nodes[n].parent as usize;
        let (sin, cos) = heading[parent].sin_cos();
        let [x, y] = from[n];
        at[n] = [at[parent][0] + x * cos - y * sin, at[parent][1] + x * sin + y * cos];
        heading[n] = heading[parent] + y.atan2(x);
    }
    // all that a packed folder holds is as small as it is, what holds a crowd only itself
    for n in 1..nodes.len() {
        packed[n] |= packed[nodes[n].parent as usize];
    }
    let crowded = packed.iter().zip(holds).map(|(&p, h)| p || h).collect();
    Packed { at, lined, crowded }
}

/// The room around one folder for its branches.
struct Room {
    gap: f32,
    aspect: f32,
    /// A line comes in from behind, which they leave free.
    back: bool,
}

/// The branches that stand around a folder: their circles, and where their dots are.
#[derive(Default)]
struct Placed {
    circles: Vec<Circle>,
    dots: Vec<[f32; 2]>,
}

impl Room {
    /// Sets a branch of these circles, its dot where it comes nearest, outside `inner` and
    /// clear of those `placed`: the way there, how far the dot, and whether the line to it
    /// crosses none. Its middle is `on` straight from its dot. `told` is taken where it serves,
    /// else a way the nearer to it the better, so that branches keep their sides.
    fn place(
        &self,
        placed: &mut Placed,
        inner: f32,
        parts: &[Circle],
        on: f32,
        told: Option<f32>,
    ) -> (f32, f32, bool) {
        let mut best: Option<(bool, f32, f32, f32)> = None;
        // from straight on, to one side and the other by turns
        let tried = (0..WAYS).map(|k| {
            let step = k.div_ceil(2) as f32 * TAU / WAYS as f32;
            if k % 2 == 0 { -step } else { step }
        });
        let mut hidden: Vec<(f32, f32)> = Vec::new();
        for angle in told.into_iter().chain(tried) {
            let (sin, cos) = angle.sin_cos();
            let turned = |[x, y]: [f32; 2]| [x * cos - y * sin, x * sin + y * cos];
            hidden.clear();
            for &(part, radius) in parts {
                let part = turned(part);
                let patch = ([0.0; 2], inner);
                for &([x, y], other) in placed.circles.iter().chain([&patch]) {
                    let w = [part[0] - x, part[1] - y];
                    let along = w[0] * cos + w[1] * sin;
                    let off = w[0] * sin - w[1] * cos;
                    let reach = other + radius + self.gap;
                    let half = (reach * reach - off * off).sqrt();
                    if half > 0.0 {
                        hidden.push((-along - half, -along + half));
                    }
                }
            }
            hidden.sort_by(|a, b| a.0.total_cmp(&b.0));
            let far = hidden
                .iter()
                .fold(inner + self.gap, |far, &(a, b)| if far > a && far < b { b } else { far });
            let dot = [far * cos, far * sin];
            let crosses = placed
                .circles
                .iter()
                .any(|&(p, other)| off_line(dot, p) < other + self.gap / 2.0)
                || parts.iter().any(|&(part, radius)| {
                    let [x, y] = turned(part);
                    let at = [dot[0] + x, dot[1] + y];
                    let behind = if at[0] < 0.0 { at[1].abs() } else { at[0].hypot(at[1]) };
                    (self.back && behind < radius + self.gap / 2.0)
                        || placed.dots.iter().any(|&p| off_line(p, at) < radius + self.gap / 2.0)
                });
            let astray = told.map_or(0.0, |told| ((angle - told + PI).rem_euclid(TAU) - PI).abs());
            let cost = ((far + on) * cos / self.aspect).hypot((far + on) * sin) * (1.0 + astray);
            if best.is_none_or(|(c, least, ..)| (crosses, cost) < (c, least - 0.01)) {
                best = Some((crosses, cost, angle, far));
            }
            if told == Some(angle) && !crosses {
                break;
            }
        }
        let (crosses, _, angle, far) = best.expect("some way was tried");
        let (sin, cos) = angle.sin_cos();
        let dot = [far * cos, far * sin];
        placed.dots.push(dot);
        placed.circles.extend(parts.iter().map(|&([x, y], radius)| {
            ([dot[0] + x * cos - y * sin, dot[1] + x * sin + y * cos], radius)
        }));
        (angle, far, !crosses)
    }
}

/// Draws the smallest circles into others until only `most` are left, which still cover them.
fn merge(circles: &mut Vec<Circle>, most: usize) {
    let both = |(a, r): Circle, (b, s): Circle| -> Circle {
        let far = (b[0] - a[0]).hypot(b[1] - a[1]);
        if far + s <= r {
            (a, r)
        } else if far + r <= s {
            (b, s)
        } else {
            let radius = (far + r + s) / 2.0;
            let t = (radius - r) / far;
            ([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], radius)
        }
    };
    circles.sort_by(|a, b| b.1.total_cmp(&a.1));
    while circles.len() > most {
        let small = circles.pop().expect("more than are kept");
        let into = (0..circles.len())
            .min_by(|&a, &b| {
                let grown = |n: usize| {
                    let (_, r) = both(circles[n], small);
                    r * r - circles[n].1 * circles[n].1
                };
                grown(a).total_cmp(&grown(b))
            })
            .expect("at least one is kept");
        circles[into] = both(circles[into], small);
    }
}

/// How far `at` lies from the line from the origin to `end`.
fn off_line(end: [f32; 2], at: [f32; 2]) -> f32 {
    let long = (end[0] * end[0] + end[1] * end[1]).max(f32::MIN_POSITIVE);
    let t = ((at[0] * end[0] + at[1] * end[1]) / long).clamp(0.0, 1.0);
    (at[0] - end[0] * t).hypot(at[1] - end[1] * t)
}

/// Sets `leaves` evenly on one circle around a dot, no nearer to it than `keep` and clear of the
/// `lines` that leave it, and returns how far out they reach.
fn circle(
    rounds: &[Round],
    leaves: &[usize],
    keep: f32,
    gap: f32,
    lines: &[f32],
    from: &mut [[f32; 2]],
) -> f32 {
    if leaves.is_empty() {
        return keep;
    }
    let large = leaves.iter().map(|&l| rounds[l].radius).fold(0.0f32, f32::max);
    let mut far = keep + large;
    loop {
        let wide = |r: f32| 2.0 * ((r + gap / 2.0) / far).min(1.0).asin();
        let all: f32 = leaves.iter().map(|&l| wide(rounds[l].radius)).sum();
        let line = wide(0.0) / 2.0 + gap / 2.0 / far;
        let (start, free) = free(lines, line);
        let room: f32 = free.iter().map(|(a, b)| b - a).sum();
        if all <= room {
            let spare = (room - all) / leaves.len() as f32;
            let (mut stretch, mut used) = (0, 0.0);
            let fits = leaves.iter().all(|&leaf| {
                let wide = wide(rounds[leaf].radius);
                while let Some(&(a, b)) = free.get(stretch) {
                    // the spare after it may run over the end, the leaf itself not
                    if a + used + wide <= b + 1e-4 {
                        let angle =
                            start + a + used + wide / 2.0 + spare.min(b - a - used - wide) / 2.0;
                        from[leaf] = [far * angle.cos(), far * angle.sin()];
                        used += wide + spare;
                        return true;
                    }
                    (stretch, used) = (stretch + 1, 0.0);
                }
                false
            });
            if fits {
                return far + large;
            }
        }
        far *= (all / room.max(0.1)).clamp(1.06, 2.0);
    }
}

/// The ways round a dot left free between the `lines`, each `line` wide to either side:
/// stretches of angle counted on from the first given one.
fn free(lines: &[f32], line: f32) -> (f32, Vec<(f32, f32)>) {
    let shut = lines.iter().map(|&l| (l, line));
    let start = shut.clone().next().map_or(-FRAC_PI_2, |(at, half)| at - half);
    let mut shut: Vec<(f32, f32)> = shut
        .map(|(at, half)| {
            let from = (at - half - start).rem_euclid(TAU);
            (from, from + 2.0 * half)
        })
        .collect();
    shut.sort_by(|a, b| a.0.total_cmp(&b.0));
    // what reaches round past the start shuts the start as well
    let mut up_to = shut.iter().map(|s| s.1 - TAU).fold(0.0f32, f32::max);
    let mut free = Vec::new();
    for (from, to) in shut.into_iter().chain([(TAU, TAU)]) {
        if from > up_to {
            free.push((up_to, from));
        }
        up_to = up_to.max(to);
    }
    (start, free)
}

/// Packs the circles of `these` close around a dot, the largest innermost, ring upon ring,
/// leaving the ways of the `lines` open all the way out, and returns how far out they reach.
fn disc(
    rounds: &[Round],
    these: &[usize],
    keep: f32,
    gap: f32,
    lines: &[f32],
    from: &mut [[f32; 2]],
    lined: &mut [bool],
) -> f32 {
    let mut order = these.to_vec();
    order.sort_by(|&a, &b| rounds[b].radius.total_cmp(&rounds[a].radius));
    let close = gap * 0.35;
    // a great crowd's lines would be one fan of light: it is its closeness that says whose
    let few = these.len() <= 2 * CROWD;
    // full circles as far as it goes, to learn how many there are and how much of them is used
    let mut fill = 1.0;
    let rings = |fill: f32, from: &mut [[f32; 2]], lined: &mut [bool]| {
        let mut next = order.iter().copied().peekable();
        let (mut edge, mut ring, mut taken, mut room) = (keep, 0, 0.0, 0.0);
        while let Some(&largest) = next.peek() {
            let large = rounds[largest].radius;
            let far = edge + large;
            let (start, free) = free(lines, ((gap * 0.6) / far).min(1.0).asin());
            for (a, b) in free {
                let (mut used, mut here) = (0.0, Vec::new());
                while let Some(&leaf) = next.peek() {
                    let wide = 2.0 * ((rounds[leaf].radius + close / 2.0) / far).min(1.0).asin();
                    let most = if here.is_empty() { b - a } else { (b - a) * fill };
                    if used + wide > most {
                        break;
                    }
                    here.push((leaf, wide));
                    used += wide;
                    next.next();
                }
                taken += used;
                room += b - a;
                // and evenly over what is free
                let apart = (b - a - used) / here.len().max(1) as f32;
                let mut at = a;
                for (leaf, wide) in here {
                    let angle = start + at + (wide + apart) / 2.0;
                    from[leaf] = [far * angle.cos(), far * angle.sin()];
                    lined[leaf] = few && ring == 0;
                    at += wide + apart;
                }
            }
            edge = far + large + close;
            ring += 1;
        }
        (edge, ring, taken / room.max(f32::MIN_POSITIVE))
    };
    let (edge, most, used) = rings(fill, from, lined);
    // every circle equally full: the last is no torn-off arc
    fill = used;
    while fill < 1.0 {
        let (edge, count, _) = rings(fill, from, lined);
        if count <= most {
            return edge;
        }
        fill += 0.03;
    }
    if used < 1.0 {
        rings(1.0, from, lined);
    }
    edge
}

/// A circle around all of these, with its middle straight on from the dot.
fn around(all: &[([f32; 2], f32)]) -> Round {
    let edge = |sign: f32| all.iter().map(|(at, r)| sign * at[0] + r).fold(f32::MIN, f32::max);
    let on = (edge(1.0) - edge(-1.0)) / 2.0;
    let reach = all.iter().map(|(at, r)| (at[0] - on).hypot(at[1]) + r);
    Round { on, radius: reach.fold(0.0, f32::max) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(parent: u32, radius: f32) -> Node {
        Node { parent, radius, toward: None }
    }

    fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    #[test]
    fn nothing_lies_on_another_nor_on_a_line() {
        let mut nodes = vec![node(0, 9.0)];
        nodes.extend((0..6).map(|n| node(0, 2.0 + n as f32)));
        for folder in 1..6 {
            nodes.extend((0..folder * 7).map(|n| node(folder, 0.5 + (n % 3) as f32)));
        }
        nodes.extend((0..600).map(|n| node(3, 0.3 + (n % 7) as f32 / 10.0)));
        // and a folder of many small ones
        for n in 0..40 {
            let folder = nodes.len() as u32;
            nodes.push(node(4, 1.0));
            nodes.extend((0..n % 5).map(|_| node(folder, 0.5)));
        }
        // folders within folders, a chain and a crowd
        let deep = nodes.len() as u32;
        nodes.extend([2, deep, deep + 1, 2, 2].map(|parent| node(parent, 2.0)));
        for folder in deep..deep + 5 {
            nodes.extend((0..9).map(|_| node(folder, 0.7)));
        }
        for aspect in [0.5, 1.0, 2.0] {
            let Packed { at, lined, .. } = pack(&nodes, 1.0, aspect);
            assert_eq!(at[0], [0.0; 2]);
            for (a, one) in nodes.iter().enumerate() {
                for (b, other) in nodes.iter().enumerate().skip(a + 1) {
                    let far = apart(at[a], at[b]);
                    assert!(far >= one.radius + other.radius + 0.3, "{a} {b} {far}");
                }
                for (end, line) in nodes.iter().enumerate().skip(1) {
                    let start = line.parent as usize;
                    if a == end || a == start || !lined[end] {
                        continue;
                    }
                    let [p, q] = [at[start], at[end]];
                    let way = [q[0] - p[0], q[1] - p[1]];
                    let far = off_line(way, [at[a][0] - p[0], at[a][1] - p[1]]);
                    assert!(far >= one.radius, "{a} on the line {start} {end}: {far}");
                }
            }
        }
    }

    #[test]
    fn files_lie_close_and_a_chain_stays_short() {
        // a folder of files with one large folder in it, and that the same, six deep
        let mut nodes = vec![node(0, 3.0)];
        let mut folder = 0;
        for _ in 0..6 {
            nodes.extend((0..100).map(|_| node(folder, 0.5)));
            let next = nodes.len() as u32;
            nodes.push(node(folder, 3.0));
            folder = next;
        }
        nodes.extend((0..2000).map(|_| node(folder, 0.5)));
        let Packed { at, .. } = pack(&nodes, 1.0, 1.0);
        let reach = at.iter().map(|&p| apart(p, [0.0; 2])).fold(0.0f32, f32::max);
        for (n, node) in nodes.iter().enumerate().skip(1) {
            let far = apart(at[n], at[node.parent as usize]);
            // the last patch is large, and only the branch that holds it goes round it
            let most = if node.radius < 1.0 { 130.0 } else { 160.0 };
            assert!(far < most, "{n}: {far} of {reach}");
        }
    }
}
