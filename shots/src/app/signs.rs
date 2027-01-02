//! The sign of each tool, in a few strokes: what it leaves on a picture.

use std::f32::consts::TAU;

use desk::sketch::{At, Sketch};
use qxtui::Color;

use super::tools::Tool;

const LINE: f32 = 0.27;

/// The letter that stands for it where nothing can be drawn.
pub fn letter(tool: Tool) -> &'static str {
    match tool {
        Tool::Move => "✥",
        Tool::Select => "⬚",
        Tool::Brush => "✎",
        Tool::Eraser => "▱",
        Tool::Clone => "⧉",
        Tool::Heal => "✚",
        Tool::Lighten => "☽",
        Tool::Fade => "▒",
        Tool::Filter => "✦",
        Tool::Arrow => "↗",
        Tool::Line => "╱",
        Tool::Box => "□",
        Tool::Oval => "○",
        Tool::Pen => "~",
        Tool::Marker => "▬",
        Tool::Text => "T",
        Tool::Number => "①",
        Tool::Blur => "▦",
        Tool::Spot => "◎",
        Tool::Zoom => "⌕",
        Tool::Cut => "⌗",
        Tool::Light => "☼",
        Tool::Curves => "∫",
        Tool::Looks => "◑",
        Tool::Frame => "▣",
        Tool::Save => "⤓",
    }
}

/// A part of a circle, from one turn to another, counted from the top to the right.
fn arc([x, y]: At, round: f32, [from, to]: At) -> Vec<At> {
    let steps = 20;
    let at = |step: i32| (from + (to - from) * step as f32 / steps as f32) * TAU;
    (0..=steps).map(|step| [x + round * at(step).sin(), y - round * at(step).cos()]).collect()
}

/// Draws it into the square with its first corner at `at`, `side` units long.
pub fn sign(marks: &mut Sketch, tool: Tool, at: At, side: f32, color: Color) {
    let place = |[x, y]: At| [at[0] + x * side, at[1] + y * side];
    let mut path = |points: &[At], wide: f32, alpha: f32| {
        for two in points.windows(2) {
            marks.stroke(place(two[0]), place(two[1]), wide, color, alpha);
        }
    };
    let around = |[a, b]: [At; 2]| [a, [b[0], a[1]], b, [a[0], b[1]], a];
    match tool {
        Tool::Move => {
            path(&[[0.5, 0.04], [0.5, 0.96]], LINE, 1.0);
            path(&[[0.04, 0.5], [0.96, 0.5]], LINE, 1.0);
            for (x, y) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                let at = |far: f32, off: f32| [0.5 + x * far - y * off, 0.5 + y * far + x * off];
                path(&[at(0.32, 0.14), at(0.46, 0.0), at(0.32, -0.14)], LINE, 1.0);
            }
        }
        Tool::Select => {
            let all = around([[0.06, 0.12], [0.94, 0.88]]);
            for side in all.windows(2) {
                let at = |part: f32| [0, 1].map(|n| side[0][n] + (side[1][n] - side[0][n]) * part);
                for step in 0..3 {
                    let from = step as f32 / 3.0 + 0.06;
                    path(&[at(from), at(from + 0.2)], LINE, 1.0);
                }
            }
        }
        Tool::Brush => {
            path(&[[0.94, 0.06], [0.46, 0.58]], LINE * 1.9, 1.0);
            path(&[[0.34, 0.66], [0.22, 0.80], [0.08, 0.92]], LINE * 3.0, 0.9);
        }
        Tool::Eraser => {
            path(
                &[[0.34, 0.90], [0.06, 0.62], [0.58, 0.10], [0.92, 0.44], [0.46, 0.90]],
                LINE,
                1.0,
            );
            path(&[[0.32, 0.36], [0.66, 0.70]], LINE, 1.0);
            path(&[[0.34, 0.90], [0.94, 0.90]], LINE, 1.0);
        }
        Tool::Clone => {
            path(&arc([0.5, 0.26], 0.20, [0.0, 1.0]), LINE, 1.0);
            path(&[[0.42, 0.46], [0.36, 0.66]], LINE, 1.0);
            path(&[[0.58, 0.46], [0.64, 0.66]], LINE, 1.0);
            path(&around([[0.10, 0.66], [0.90, 0.80]]), LINE, 1.0);
            path(&[[0.10, 0.95], [0.90, 0.95]], LINE, 1.0);
        }
        Tool::Heal => {
            // a plaster that leans
            let at = |x: f32, y: f32| [0.5 + (x + y) * 0.707, 0.5 + (y - x) * 0.707];
            let (long, half) = (0.30, 0.19);
            let end = |way: f32| -> Vec<At> {
                let angle = |step: i32| (step as f32 / 12.0 - 0.5) * TAU / 2.0;
                let of =
                    |step| at(way * (long + angle(step).cos() * half), angle(step).sin() * half);
                (0..=12).map(of).collect()
            };
            let (one, other) = (end(1.0), end(-1.0));
            path(&one, LINE, 1.0);
            path(&other, LINE, 1.0);
            path(&[one[0], other[0]], LINE, 1.0);
            path(&[one[12], other[12]], LINE, 1.0);
            path(&[at(-0.13, -half), at(-0.13, half)], LINE * 0.8, 0.6);
            path(&[at(0.13, -half), at(0.13, half)], LINE * 0.8, 0.6);
        }
        Tool::Lighten => {
            path(&arc([0.5, 0.5], 0.42, [0.0, 1.0]), LINE, 1.0);
            marks.glow(place([0.40, 0.38]), side * 0.10, side * 0.24, color, 1.0);
        }
        Tool::Fade => {
            for step in 0..10 {
                let x = 0.08 + step as f32 * 0.093;
                let seen = 1.0 - step as f32 * 0.095;
                path(&[[x, 0.20], [x, 0.80]], side * 0.10, seen);
            }
        }
        Tool::Filter => {
            for (at, far) in [([0.40, 0.56], 0.40), ([0.82, 0.18], 0.17)] {
                let four = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
                for nth in 0..4 {
                    let tip = |(x, y): (f32, f32)| [at[0] + x * far, at[1] + y * far];
                    let (a, b) = (four[nth], four[(nth + 1) % 4]);
                    let near = [at[0] + (a.0 + b.0) * far * 0.2, at[1] + (a.1 + b.1) * far * 0.2];
                    path(&[tip(a), near, tip(b)], LINE, 1.0);
                }
            }
        }
        Tool::Arrow => {
            path(&[[0.10, 0.90], [0.86, 0.14]], LINE, 1.0);
            path(&[[0.38, 0.12], [0.88, 0.12], [0.88, 0.62]], LINE, 1.0);
        }
        Tool::Line => path(&[[0.08, 0.92], [0.92, 0.08]], LINE, 1.0),
        Tool::Box => path(&around([[0.05, 0.14], [0.95, 0.86]]), LINE, 1.0),
        Tool::Oval => path(&arc([0.5, 0.5], 0.43, [0.0, 1.0]), LINE, 1.0),
        Tool::Pen => {
            let wave = |step: i32| {
                let x = step as f32 / 20.0;
                [0.04 + x * 0.92, 0.5 - (x * TAU * 1.25).sin() * 0.30 * (1.0 - x * 0.35)]
            };
            path(&(0..=20).map(wave).collect::<Vec<_>>(), LINE, 1.0);
        }
        Tool::Marker => path(&[[0.14, 0.62], [0.86, 0.38]], LINE * 4.4, 0.62),
        Tool::Text => {
            path(&[[0.14, 0.28], [0.14, 0.12], [0.86, 0.12], [0.86, 0.28]], LINE, 1.0);
            path(&[[0.50, 0.12], [0.50, 0.92]], LINE, 1.0);
        }
        Tool::Number => {
            path(&arc([0.5, 0.5], 0.46, [0.0, 1.0]), LINE, 1.0);
            path(&[[0.40, 0.34], [0.53, 0.25], [0.53, 0.76]], LINE, 1.0);
        }
        Tool::Blur => {
            for nth in 0..9 {
                let spot = place([0.18 + (nth % 3) as f32 * 0.32, 0.18 + (nth / 3) as f32 * 0.32]);
                let seen = [1.0, 0.45, 0.8, 0.5, 0.9, 0.3, 0.75, 0.35, 0.6][nth];
                marks.disc(spot, side * 0.13, color, seen);
            }
        }
        Tool::Spot => marks.glow(place([0.5, 0.5]), side * 0.24, side * 0.34, color, 1.0),
        Tool::Zoom => {
            path(&arc([0.42, 0.42], 0.34, [0.0, 1.0]), LINE, 1.0);
            path(&[[0.68, 0.68], [0.95, 0.95]], LINE * 1.3, 1.0);
        }
        Tool::Cut => {
            path(&[[0.24, 0.02], [0.24, 0.76], [0.98, 0.76]], LINE, 1.0);
            path(&[[0.02, 0.24], [0.76, 0.24], [0.76, 0.98]], LINE, 1.0);
        }
        Tool::Light => {
            for ray in 0..8 {
                let (sin, cos) = (ray as f32 / 8.0 * TAU).sin_cos();
                let at = |far: f32| [0.5 + sin * far, 0.5 - cos * far];
                path(&[at(0.38), at(0.50)], LINE, 1.0);
            }
            marks.disc(place([0.5, 0.5]), side * 0.22, color, 1.0);
        }
        Tool::Looks => {
            path(&arc([0.5, 0.5], 0.44, [0.0, 1.0]), LINE, 1.0);
            for step in 0..9 {
                let x = 0.54 + step as f32 * 0.045;
                let high = (0.40f32.powi(2) - (x - 0.5).powi(2)).max(0.0).sqrt();
                path(&[[x, 0.5 - high], [x, 0.5 + high]], side * 0.05, 1.0);
            }
        }
        Tool::Frame => {
            path(&around([[0.02, 0.08], [0.98, 0.92]]), LINE, 0.55);
            path(&[[0.26, 0.5], [0.74, 0.5]], side * 0.34, 1.0);
        }
        Tool::Curves => {
            path(&[[0.06, 0.06], [0.06, 0.94], [0.94, 0.94]], LINE, 0.55);
            let way: Vec<At> = (0..=16)
                .map(|step| {
                    let x = step as f32 / 16.0;
                    let y = x * x * (3.0 - 2.0 * x);
                    [0.14 + 0.80 * x, 0.86 - 0.78 * y]
                })
                .collect();
            path(&way, LINE, 1.0);
        }
        Tool::Save => {
            path(&[[0.5, 0.04], [0.5, 0.62]], LINE, 1.0);
            path(&[[0.26, 0.40], [0.5, 0.64], [0.74, 0.40]], LINE, 1.0);
            path(&[[0.06, 0.66], [0.06, 0.94], [0.94, 0.94], [0.94, 0.66]], LINE, 1.0);
        }
    }
}

/// The sign of a group: a folder, and where one sees what is in it that is open.
pub fn folder(marks: &mut Sketch, is_open: bool, at: At, side: f32, color: Color) {
    let place = |[x, y]: At| [at[0] + x * side, at[1] + y * side];
    let mut path = |points: &[At], alpha: f32| {
        for two in points.windows(2) {
            marks.stroke(place(two[0]), place(two[1]), LINE, color, alpha);
        }
    };
    let back = [[0.04, 0.84], [0.04, 0.18], [0.36, 0.18], [0.46, 0.32], [0.90, 0.32]];
    path(&back, 1.0);
    match is_open {
        true => {
            path(&[[0.90, 0.32], [0.90, 0.46]], 1.0);
            path(&[[0.04, 0.84], [0.22, 0.48], [1.06, 0.48], [0.88, 0.84], [0.04, 0.84]], 1.0);
        }
        false => path(&[[0.90, 0.32], [0.96, 0.38], [0.96, 0.84], [0.04, 0.84]], 1.0),
    }
}

/// What stands on a button that has no name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draws {
    Back,
    Again,
    Eye,
    Shut,
    Panel,
    Whole,
    Plus,
    Minus,
    Mask,
    Double,
    Merge,
    Up,
    Down,
    Delete,
    /// The picture, or what is in it, the other way round.
    Left,
    Right,
    Mirror,
    Flip,
    /// Takes a colour from somewhere.
    Drop,
    /// There is more to choose.
    More,
    /// A group, of which one sees what is in it, or not.
    Open,
    Closed,
}

impl Draws {
    pub fn letter(self) -> &'static str {
        match self {
            Draws::Back => "↶",
            Draws::Again => "↷",
            Draws::Eye => "◉",
            Draws::Shut => "·",
            Draws::Panel => "◨",
            Draws::Whole => "⛶",
            Draws::Plus => "+",
            Draws::Minus => "−",
            Draws::Mask => "◐",
            Draws::Double => "⧉",
            Draws::Merge => "⤓",
            Draws::Up => "↑",
            Draws::Down => "↓",
            Draws::Delete => "×",
            Draws::Left => "↺",
            Draws::Right => "↻",
            Draws::Mirror => "⇆",
            Draws::Flip => "⇅",
            Draws::Drop => "⌖",
            Draws::More => "…",
            Draws::Open => "▾",
            Draws::Closed => "▸",
        }
    }
}

/// Draws it into the square with its first corner at `at`, `side` units long.
pub fn draws(marks: &mut Sketch, of: Draws, at: At, side: f32, color: Color, seen: f32) {
    let place = |[x, y]: At| [at[0] + x * side, at[1] + y * side];
    let mut path = |points: &[At]| {
        for two in points.windows(2) {
            marks.stroke(place(two[0]), place(two[1]), LINE, color, seen);
        }
    };
    let around = |[a, b]: [At; 2]| [a, [b[0], a[1]], b, [a[0], b[1]], a];
    let flipped = |points: &[At], is_on: bool| -> Vec<At> {
        points.iter().map(|[x, y]| [if is_on { 1.0 - x } else { *x }, *y]).collect()
    };
    match of {
        Draws::Back | Draws::Again => {
            let is_on = of == Draws::Again;
            let mut way = vec![[0.10, 0.36], [0.62, 0.36]];
            way.extend(arc([0.62, 0.60], 0.24, [0.0, 0.5]));
            way.push([0.28, 0.84]);
            path(&flipped(&way, is_on));
            path(&flipped(&[[0.32, 0.12], [0.08, 0.36], [0.32, 0.60]], is_on));
        }
        Draws::Eye | Draws::Shut => {
            let lid = |up: f32| -> Vec<At> {
                (0..=12)
                    .map(|step| {
                        let x = step as f32 / 12.0;
                        [x, 0.5 - up * 0.34 * (x * TAU / 2.0).sin()]
                    })
                    .collect()
            };
            path(&lid(-1.0));
            if of == Draws::Eye {
                path(&lid(1.0));
                marks.disc(place([0.5, 0.5]), side * 0.16, color, seen);
            }
        }
        Draws::Panel => {
            path(&around([[0.04, 0.14], [0.96, 0.86]]));
            path(&[[0.62, 0.14], [0.62, 0.86]]);
        }
        Draws::Whole => {
            for (x, y) in [(0.06, 0.12), (0.94, 0.12), (0.94, 0.88), (0.06, 0.88)] {
                let by = |v: f32| if v < 0.5 { 0.26 } else { -0.26 };
                path(&[[x + by(x), y], [x, y], [x, y + by(y)]]);
            }
        }
        Draws::Plus => {
            path(&[[0.5, 0.12], [0.5, 0.88]]);
            path(&[[0.12, 0.5], [0.88, 0.5]]);
        }
        Draws::Minus => path(&[[0.12, 0.5], [0.88, 0.5]]),
        Draws::Mask => {
            path(&around([[0.02, 0.10], [0.98, 0.90]]));
            marks.disc(place([0.5, 0.5]), side * 0.24, color, seen);
        }
        Draws::Double => {
            path(&around([[0.30, 0.06], [0.94, 0.66]]));
            path(&[[0.30, 0.32], [0.06, 0.32], [0.06, 0.94], [0.70, 0.94], [0.70, 0.66]]);
        }
        Draws::Merge => {
            path(&[[0.5, 0.04], [0.5, 0.64]]);
            path(&[[0.26, 0.42], [0.5, 0.66], [0.74, 0.42]]);
            path(&[[0.06, 0.92], [0.94, 0.92]]);
        }
        Draws::Up | Draws::Down => {
            let turn = |points: &[At]| -> Vec<At> {
                let is_up = of == Draws::Up;
                points.iter().map(|[x, y]| [*x, if is_up { *y } else { 1.0 - y }]).collect()
            };
            path(&turn(&[[0.5, 0.94], [0.5, 0.10]]));
            path(&turn(&[[0.20, 0.40], [0.5, 0.10], [0.80, 0.40]]));
        }
        Draws::Delete => {
            path(&[[0.06, 0.22], [0.94, 0.22]]);
            path(&[[0.36, 0.20], [0.36, 0.06], [0.64, 0.06], [0.64, 0.20]]);
            path(&[[0.16, 0.24], [0.24, 0.96], [0.76, 0.96], [0.84, 0.24]]);
            path(&[[0.40, 0.42], [0.42, 0.78]]);
            path(&[[0.60, 0.42], [0.58, 0.78]]);
        }
        Draws::Left | Draws::Right => {
            let is_left = of == Draws::Left;
            path(&flipped(&arc([0.48, 0.55], 0.40, [-0.64, 0.18]), is_left));
            path(&flipped(&[[0.90, 0.06], [0.86, 0.38], [0.54, 0.34]], is_left));
        }
        Draws::Mirror | Draws::Flip => {
            let turn = |points: &[At]| -> Vec<At> {
                let is_up = of == Draws::Flip;
                points.iter().map(|[x, y]| if is_up { [*y, *x] } else { [*x, *y] }).collect()
            };
            path(&turn(&[[0.5, 0.02], [0.5, 0.98]]));
            let side = [[0.34, 0.20], [0.34, 0.84], [0.02, 0.84], [0.34, 0.20]];
            path(&turn(&side));
            path(&turn(&flipped(&side, true)));
        }
        Draws::Open | Draws::Closed => {
            let turn = |points: &[At]| -> Vec<At> {
                let is_open = of == Draws::Open;
                points.iter().map(|[x, y]| if is_open { [*y, *x] } else { [*x, *y] }).collect()
            };
            path(&turn(&[[0.34, 0.16], [0.68, 0.50], [0.34, 0.84]]));
        }
        Draws::More => {
            for x in [0.14, 0.5, 0.86] {
                marks.disc(place([x, 0.5]), side * 0.10, color, seen);
            }
        }
        Draws::Drop => {
            path(&[
                [0.06, 0.94],
                [0.12, 0.72],
                [0.54, 0.30],
                [0.70, 0.46],
                [0.28, 0.88],
                [0.06, 0.94],
            ]);
            path(&[[0.44, 0.20], [0.80, 0.56]]);
            path(&[[0.64, 0.36], [0.88, 0.12]]);
            path(&[[0.70, 0.42], [0.94, 0.18]]);
        }
    }
}
