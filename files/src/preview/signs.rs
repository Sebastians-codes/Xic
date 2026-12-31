//! The player's signs, drawn from their outlines at the size they are needed: a character has
//! one size, and hardly a font has them all.

use std::sync::{Mutex, PoisonError};

use qxtui::render::Mask;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Play,
    Pause,
    /// Ten seconds back.
    Back,
    /// Ten seconds on.
    On,
    Sound,
    Muted,
    /// The whole window for it.
    Whole,
    /// Out of the whole window again.
    Framed,
    Turn,
    /// The one before and the one after.
    Before,
    After,
    /// Smaller and larger.
    Less,
    More,
    /// What is there to be heard, and what is there to be read.
    Note,
    Page,
    /// The list of chapters.
    List,
}

type Kept = Vec<(Sign, u16, &'static Mask)>;

/// `sign` as a mask of `side` x `side` pixels. Each is drawn once and kept for good: there are
/// as many as there are signs and sizes of cell.
pub fn mask(sign: Sign, side: u16) -> &'static Mask {
    static KEPT: Mutex<Kept> = Mutex::new(Vec::new());
    let side = side.clamp(1, 256);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((.., mask)) = kept.iter().find(|(s, w, _)| (*s, *w) == (sign, side)) {
        return mask;
    }
    let bytes = Box::leak(covered(sign, side).into_boxed_slice());
    let mask = Box::leak(Box::new(Mask { bytes, width: side, height: side }));
    kept.push((sign, side, mask));
    mask
}

/// How much of each pixel `sign` covers.
pub fn covered(sign: Sign, side: u16) -> Vec<u8> {
    let half = f32::from(side) / 2.0;
    let at = |n: u16| (f32::from(n) + 0.5) / half - 1.0;
    let mut bytes = Vec::with_capacity(usize::from(side).pow(2));
    for y in 0..side {
        for x in 0..side {
            let far = away(sign, [at(x), at(y)], 1.0 / half) * half;
            bytes.push(((0.5 - far).clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    bytes
}

type At = [f32; 2];

/// How far `at` is outside of `sign`, which reaches from -1 to 1 both ways; less than nothing
/// inside. `pixel` is a pixel's side.
fn away(sign: Sign, at: At, pixel: f32) -> f32 {
    // two pixels at 24, and never so thin that it gets grey
    let pen = 0.085_f32.max(pixel * 0.75);
    match sign {
        Sign::Play => within(&[[-0.42, -0.68], [0.72, 0.0], [-0.42, 0.68]], at) - 0.09,
        Sign::Pause => {
            let bar = |x: f32| boxed([at[0] - x, at[1]], [0.17, 0.66], 0.08);
            bar(-0.36).min(bar(0.36))
        }
        Sign::Back => ten(at, pen).min(round([at[0], at[1] - 0.1], pen)),
        Sign::On => ten(at, pen).min(round([-at[0], at[1] - 0.1], pen)),
        Sign::List => {
            let row = |y: f32| boxed([at[0], at[1] - y], [0.68, pen], pen);
            row(-0.48).min(row(0.0)).min(row(0.48))
        }
        Sign::Turn => round([-at[0], at[1] - 0.1], pen),
        Sign::Before | Sign::After => {
            let x = if sign == Sign::Before { at[0] } else { -at[0] };
            stroke([0.26, 0.58], [-0.3, 0.0], [x, at[1].abs()]) - pen
        }
        Sign::Less => stroke([-0.56, 0.0], [0.56, 0.0], at) - pen,
        Sign::More => {
            stroke([-0.56, 0.0], [0.56, 0.0], at).min(stroke([0.0, -0.56], [0.0, 0.56], at)) - pen
        }
        Sign::Sound => {
            let wave = |radius: f32| arc([at[0] - 0.08, at[1]], radius, 0.86) - pen;
            speaker(at).min(wave(0.36)).min(wave(0.72))
        }
        Sign::Muted => {
            let line = |from: At, to: At| stroke(from, to, at) - pen;
            let cross = line([0.32, -0.27], [0.86, 0.27]).min(line([0.32, 0.27], [0.86, -0.27]));
            speaker(at).min(cross)
        }
        Sign::Note => {
            let line = |from: At, to: At| stroke(from, to, at) - pen;
            let head = |x: f32, y: f32| length([(at[0] - x) * 0.85, at[1] - y]) - 0.2;
            let stems = line([-0.3, -0.5], [-0.3, 0.52]).min(line([0.62, -0.7], [0.62, 0.32]));
            let beam = [[-0.3, -0.6], [0.62, -0.8], [0.62, -0.5], [-0.3, -0.3]];
            stems.min(within(&beam, at) - 0.04).min(head(-0.5, 0.54)).min(head(0.42, 0.34))
        }
        Sign::Page => {
            let line = |y: f32, to: f32| stroke([-0.28, y], [to, y], at) - pen * 0.8;
            let edge = boxed(at, [0.58, 0.78], 0.14).abs() - pen;
            edge.min(line(-0.32, 0.28)).min(line(0.0, 0.28)).min(line(0.32, 0.06))
        }
        Sign::Whole | Sign::Framed => {
            // the four corners are one, folded over
            let at = at.map(f32::abs);
            let (tip, end) = if sign == Sign::Whole { (0.76, 0.32) } else { (0.3, 0.76) };
            stroke([tip, end], [tip, tip], at).min(stroke([end, tip], [tip, tip], at)) - pen
        }
    }
}

/// A ring open at the upper left, with a head at its top that points to the left.
fn round(at: At, pen: f32) -> f32 {
    const RADIUS: f32 = 0.74;
    // the open quarter is the upper left one
    let open = at[0] < 0.0 && at[1] < 0.0;
    let ring = if open {
        length([at[0] + RADIUS, at[1]]).min(length([at[0], at[1] + RADIUS]))
    } else {
        (length(at) - RADIUS).abs()
    };
    let head = [[0.04, -RADIUS - 0.27], [0.04, -RADIUS + 0.27], [-0.32, -RADIUS]];
    (ring - pen).min(within(&head, at) - 0.03)
}

/// The number in the ring.
fn ten(at: At, pen: f32) -> f32 {
    let pen = pen * 0.85;
    let one =
        stroke([-0.2, -0.13], [-0.2, 0.35], at).min(stroke([-0.32, -0.05], [-0.2, -0.13], at));
    let nought = boxed([at[0] - 0.17, at[1] - 0.11], [0.15, 0.24], 0.15).abs();
    one.min(nought) - pen
}

fn speaker(at: At) -> f32 {
    let outline =
        [[-0.84, -0.2], [-0.56, -0.2], [-0.16, -0.56], [-0.16, 0.56], [-0.56, 0.2], [-0.84, 0.2]];
    within(&outline, at) - 0.07
}

/// The part of a ring that opens to the right, `wide` to each side.
fn arc(at: At, radius: f32, wide: f32) -> f32 {
    let at = [at[0], at[1].abs()];
    if at[1].atan2(at[0]) <= wide {
        (length(at) - radius).abs()
    } else {
        length([at[0] - radius * wide.cos(), at[1] - radius * wide.sin()])
    }
}

fn length(at: At) -> f32 {
    at[0].hypot(at[1])
}

/// How far `at` is from the line between two points.
fn stroke(from: At, to: At, at: At) -> f32 {
    let along = [to[0] - from[0], to[1] - from[1]];
    let off = [at[0] - from[0], at[1] - from[1]];
    let part = (off[0] * along[0] + off[1] * along[1]) / (along[0].powi(2) + along[1].powi(2));
    let part = part.clamp(0.0, 1.0);
    length([off[0] - along[0] * part, off[1] - along[1] * part])
}

/// How far `at` is outside of a box round the middle with rounded corners.
fn boxed(at: At, half: At, radius: f32) -> f32 {
    let x = at[0].abs() - half[0] + radius;
    let y = at[1].abs() - half[1] + radius;
    length([x.max(0.0), y.max(0.0)]) + x.max(y).min(0.0) - radius
}

/// How far `at` is outside of what the corners go round.
fn within(corners: &[At], at: At) -> f32 {
    let mut near = f32::MAX;
    let mut inside = false;
    let mut last = corners[corners.len() - 1];
    for &corner in corners {
        near = near.min(stroke(last, corner, at));
        let crosses = (corner[1] > at[1]) != (last[1] > at[1]);
        let slope = (last[0] - corner[0]) / (last[1] - corner[1]);
        if crosses && at[0] < corner[0] + slope * (at[1] - corner[1]) {
            inside = !inside;
        }
        last = corner;
    }
    if inside { -near } else { near }
}
