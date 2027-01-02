//! What the drawings of our programs are put together from: points and marks added together, the
//! light a chosen row stands in, and words that stand free.

use std::f32::consts::FRAC_PI_2;

use qxtui::Color;
use qxtui::core::canvas::Canvas;
use qxtui::render::drawing::{Mark, MarkKind, Marks, Measure, Points, Units};
use qxtui::render::{Anchor, TextStyle, width};

use crate::glide::between;

#[derive(Default)]
pub struct Sketch {
    points: Vec<At>,
    marks: Vec<Mark>,
    /// The same as QxTui takes them. It counts every change of those, and a field has thousands of
    /// marks in each frame: they are handed over once.
    drawn: (Points, Marks),
    /// The width last drawn with, in units and as a mark has it.
    width: (f32, Option<Measure>),
    /// The terminal has only the dots of its characters, one unit each. A place then lies on a
    /// whole one: between two of them a line would skip some.
    dots: bool,
    /// What the dots are on: they fade into it.
    ground: Color,
    /// Where words stand.
    words: Vec<([At; 2], f32)>,
    /// How much of all of it is taken away, 0 to 1.
    veil: f32,
}

pub type At = [f32; 2];

/// Where something stands in light, in units.
#[derive(Clone, Copy)]
pub struct Shelf {
    /// Where it begins and where nothing is left of it.
    pub across: [f32; 2],
    pub foot: f32,
    /// How far up the light goes.
    pub high: f32,
}

/// The line that leads from what is chosen to what is shown of it: how wide it is, how much of it is
/// seen once it has left its row, and how far above the foot of a row it lies, in rows. Two widgets
/// that each draw a part of it have all three the same, so that no joint shows.
pub const LEAD: f32 = 0.3;
pub const LED: f32 = 0.5;
pub const LIES: f32 = 0.06;
/// How round its bends are, in units.
const BEND: f32 = 3.2;

/// How high it is in a column, its colour and its alpha.
pub type Glow = (f32, Color, f32);

/// How wide the columns of a light are, in units, where a pixel is so many: as narrow as whole
/// pixels and a mark's width allow.
pub fn grain(pixel: f32) -> f32 {
    (1.0 / 16.0 / pixel - 0.01).ceil().max(1.0) * pixel
}

impl Sketch {
    /// Empty, and for what `canvas` can draw.
    pub fn begin(&mut self, canvas: &Canvas<'_>) {
        self.words.clear();
        self.veil = 0.0;
        self.dots = !canvas.has_shapes();
        self.ground = canvas.theme().overlay_ground();
        self.points.clear();
        self.marks.clear();
    }

    /// Of all that is drawn from now on only so much is seen, 0 to 1.
    pub fn fade(&mut self, seen: f32) {
        self.veil = 1.0 - seen;
    }

    /// What was drawn since it began, for the canvas: nothing can be added after it.
    pub fn drawn(&mut self) -> (&Points, &Marks) {
        std::mem::swap(self.drawn.0.edit(), &mut self.points);
        std::mem::swap(self.drawn.1.edit(), &mut self.marks);
        (&self.drawn.0, &self.drawn.1)
    }

    pub fn dots(&self) -> bool {
        self.dots
    }

    /// Words are to stand there, of which so much is `seen`: what is drawn has to ask
    /// [`Sketch::open`].
    pub fn leave(&mut self, room: [At; 2], seen: f32) {
        self.words.push((room, seen));
    }

    /// Where the first ones do.
    pub fn words(&self) -> Option<[At; 2]> {
        self.words.first().map(|(room, _)| *room)
    }

    /// How much of a line may be seen at a place, 0 to 1: it makes way for words, and softly.
    pub fn open(&self, at: At) -> f32 {
        let free = |(room, seen): &([At; 2], f32)| 1.0 - (1.0 - self.beside(at, *room)) * seen;
        self.words.iter().map(free).fold(1.0, f32::min)
    }

    fn beside(&self, [x, y]: At, [[left, top], [right, foot]]: [At; 2]) -> f32 {
        let [across, down] = [(left - x).max(x - right), (top - y).max(y - foot)];
        if self.dots {
            // a piece that ends beside them may begin a dot nearer
            return if across.max(down) <= 1.0 { 0.0 } else { 1.0 };
        }
        let away = (across / 12.0).max(down / 3.0).clamp(0.0, 1.0);
        away * away * (3.0 - 2.0 * away)
    }

    /// What was drawn first comes over the rest.
    pub fn turn_over(&mut self) {
        self.marks.reverse();
    }

    fn point(&mut self, at: At) -> u32 {
        let at = if self.dots { at.map(f32::round) } else { at };
        self.points.push(at);
        self.points.len() as u32 - 1
    }

    fn mark(&mut self, mark: Mark) {
        let alpha = part(f32::from(mark.alpha) / 255.0 * (1.0 - self.veil) + 1e-4);
        self.marks.push(Mark { alpha, ..mark });
    }

    pub fn line(&mut self, from: At, to: At, width: f32, color: Color, alpha: f32) {
        let (a, b) = (self.point(from), self.point(to));
        self.mark(Mark { alpha: part(alpha), ..Mark::line(a, b, Measure::fixed(width), color) });
    }

    /// A piece of a longer line, in the colour and with the alpha it has at its end. It fades by
    /// letting through what is behind the window, which may be of any colour. One that begins where
    /// the last one ended goes on from it, and from its colour and alpha: no joint shows.
    pub fn stroke(&mut self, from: At, to: At, width: f32, color: Color, alpha: f32) {
        if self.dots {
            // one that is as good as gone would take its colour to the others in its characters
            if alpha >= 0.05 {
                self.line(from, to, width, self.ground.mix(color, alpha), 1.0);
            }
            return;
        }
        let before = self.ends_at(from);
        let a = before.unwrap_or_else(|| self.point(from));
        let b = self.point(to);
        let measure = match self.width {
            (same, Some(measure)) if same == width => measure,
            _ => Measure::fixed(width),
        };
        self.width = (width, Some(measure));
        let line = Mark::line(a, b, measure, color);
        self.mark(Mark { alpha: part(alpha), joined: before.is_some(), ..line });
    }

    /// The last point, if what was drawn last is a line that ends there, and that is `at`.
    fn ends_at(&self, at: At) -> Option<u32> {
        let (end, last) = (self.points.last()?, self.marks.last()?);
        let index = self.points.len() as u32 - 1;
        // worked out on two ways, the same place may differ in its last digits
        let near = [0, 1].iter().all(|&i| (end[i] - at[i]).abs() < 0.01);
        (near && last.kind == MarkKind::Line && last.b == index).then_some(index)
    }

    /// Light in a column `wide` units wide, a [`grain`], through places down it that have a colour
    /// and an alpha each: it goes from one into the next, and is cut at no whole pixel, so that
    /// what ends on a curve moves as evenly as that does.
    pub fn column(&mut self, x: f32, wide: f32, places: impl IntoIterator<Item = Glow>) {
        // a width goes by sixteenths of a unit: one too wide would shine on the columns beside it,
        // one too narrow is a pixel wide as well, and fainter
        let width = (wide * 16.0 + 0.01).floor().max(1.0) / 16.0;
        let mut last = None;
        for (y, color, alpha) in places {
            let at = [x, y];
            self.stroke(last.unwrap_or(at), at, width, color, alpha * wide / width);
            last = Some(at);
        }
    }

    /// Light that stands on a line and goes out upwards and, over `soft`, to both sides: what it
    /// lies behind is picked out.
    pub fn pool(
        &mut self,
        [[left, top], [right, foot]]: [At; 2],
        soft: f32,
        (color, alpha): (Color, f32),
        pixel: f32,
    ) {
        let wide = grain(pixel);
        let begin = left - soft;
        let columns = ((right + soft - begin) / wide) as usize;
        for column in 0..columns {
            let x = begin + (column as f32 + 0.5) * wide;
            let alpha = alpha * inside([left, right], soft, x);
            let light = [(0.0, 0.0), (0.3, 0.42), (0.65, 0.8), (1.0, 1.0)];
            self.column(
                x,
                wide,
                light.map(|(y, much)| (top + (foot - top) * y, color, alpha * much)),
            );
        }
    }

    pub fn disc(&mut self, at: At, radius: f32, color: Color, alpha: f32) {
        self.glow(at, radius, 0.0, color, alpha);
    }

    /// Light around a place, fading to nothing `reach` further out than `radius`.
    pub fn glow(&mut self, at: At, radius: f32, reach: f32, color: Color, alpha: f32) {
        let at = self.point(at);
        let (alpha, soft) = (part(alpha), (reach * 8.0) as u8);
        self.mark(Mark { alpha, soft, ..Mark::disc(at, Measure::fixed(radius.max(0.0)), color) });
    }

    /// A fine line that runs out to the right, and light standing on it, as it lies under a curve:
    /// what is chosen or typed stands there, and nothing around it is covered.
    pub fn shelf(&mut self, shelf: Shelf, color: Color, light: f32) {
        self.light(shelf, color, light);
        self.along(shelf.across, shelf.foot, 0.3, color, light * 0.9);
    }

    /// The light of a shelf without its line, for one whose line goes somewhere.
    pub fn light(&mut self, Shelf { across, foot, high }: Shelf, color: Color, light: f32) {
        const LAYERS: u32 = 14;
        let wide = high / LAYERS as f32;
        // a width goes by sixteenths of a unit: wider ones would shine on each other
        let width = (wide * 16.0 + 0.01).floor().max(1.0) / 16.0;
        for layer in 0..LAYERS {
            let up = (layer as f32 + 0.5) / LAYERS as f32;
            let alpha = light * 0.34 * (1.0 - up).powf(1.6) * wide / width;
            self.along(across, foot - high * up, width, color, alpha);
        }
    }

    /// The line of a [`Sketch::light`] that goes on: along its foot, up in the middle of a lane that is
    /// so many `columns` wide, and to `to`, where [`Sketch::led`] of what is beside it takes it up.
    pub fn lead(
        &mut self,
        Shelf { across: [from, end], foot, .. }: Shelf,
        (to, columns): (At, i32),
        ink: Color,
        much: f32,
    ) {
        let up = foot - to[1];
        if up < 0.0 {
            return;
        }
        let bend = BEND.min(up / 2.0);
        let lane = to[0] - columns as f32;
        let mut last = [from, foot];
        self.stroke(last, last, LEAD, ink, 0.0);
        let mut go = |to: At, alpha: f32| {
            self.stroke(last, to, LEAD, ink, alpha * much);
            last = to;
        };
        // it is brightest below the words, and goes on fainter
        let along = [(0.03, 0.9), (0.3, 0.9), (0.6, 0.72), (0.85, LED)];
        for (part, alpha) in along {
            go([from + (end - from) * part, foot], alpha);
        }
        go([lane - bend, foot], LED);
        if bend > 0.05 {
            let turn = |step: i32| (step as f32 / 8.0 * FRAC_PI_2).sin_cos();
            for (sin, cos) in (1..=8).map(turn) {
                go([lane - bend + bend * sin, foot - bend + bend * cos], LED);
            }
            go([lane, to[1] + bend], LED);
            for (sin, cos) in (1..=8).map(turn) {
                go([lane + bend - bend * cos, to[1] + bend - bend * sin], LED);
            }
        }
        go(to, LED);
    }

    /// The rest of that line, below a title: from `from` on, with so much `there` of it, and running
    /// out at `end`.
    pub fn led(&mut self, from: At, end: f32, ink: Color, there: f32) {
        let mut last = from;
        self.stroke(last, last, LEAD, ink, LED * there);
        for step in 1..=12 {
            let part = step as f32 / 12.0;
            let to = [from[0].max(end * part), from[1]];
            self.stroke(last, to, LEAD, ink, LED * (1.0 - part * part).powi(2));
            last = to;
        }
    }

    /// A level line that soon is all there and runs out to the right.
    fn along(&mut self, [from, to]: [f32; 2], y: f32, wide: f32, color: Color, alpha: f32) {
        // how far along, and how much of it is left there
        let parts = [0.0, 0.02, 0.05, 0.2, 0.35, 0.5, 0.65, 0.8, 0.9, 1.0];
        let left = |part: f32| (part / 0.05).min(1.0) * (1.0 - part * part).powi(2);
        for pair in parts.windows(2) {
            let [a, b] = [pair[0], pair[1]].map(|part| [from + (to - from) * part, y]);
            if pair[0] == 0.0 {
                self.stroke(a, a, wide, color, 0.0);
            }
            self.stroke(a, b, wide, color, alpha * left(pair[1]));
        }
    }

    /// A line through all of the points.
    fn path(&mut self, points: &[At], width: f32, color: Color) {
        for pair in points.windows(2) {
            self.stroke(pair[0], pair[1], width, color, 1.0);
        }
    }

    /// What [`has_figures`] has, and an `x` as the sign between two sides, in thin round figures `high` units high, its first corner at `at`.
    /// Answers how wide it is.
    pub fn figures(&mut self, text: &str, at: At, high: f32, wide: f32, color: Color) -> f32 {
        let mut x = at[0];
        for digit in text.bytes() {
            let wide_of = wide_of(digit);
            let points: &[f32] = match digit {
                b':' => &[0.30, 0.74],
                b'.' => &[0.97],
                _ => &[],
            };
            for y in points {
                let at = [x + high * wide_of / 2.0, at[1] + y * high];
                self.disc(at, wide * 0.75, color, 1.0);
            }
            for path in figure(digit) {
                let points: Vec<At> =
                    path.iter().map(|p| [x + p[0] * high, at[1] + p[1] * high]).collect();
                self.path(&points, wide, color);
                if self.dots && high > 14.0 {
                    // one dot wide is too thin for large ones to be read from afar
                    for [right, down] in [[1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
                        let points: Vec<At> =
                            points.iter().map(|p| [p[0] + right, p[1] + down]).collect();
                        self.path(&points, wide, color);
                    }
                }
            }
            x += high * (wide_of + APART);
        }
        x - at[0] - high * APART
    }
}

/// How wide a figure is that is 1 high, and how far it is from the next.
const FIGURE: f32 = 0.56;
const APART: f32 = 0.20;

/// Whether all of a text can be drawn in figures: digits, what stands between them in a number, a
/// time or a date, and the letters of a colour.
pub fn has_figures(text: &str) -> bool {
    text.bytes().all(|c| {
        matches!(c, b'0'..=b'9' | b'a'..=b'f' | b' ' | b'#' | b'%' | b'('..=b'/' | b':')
            && c != b'*'
    })
}

/// How wide a text is in figures that are 1 high.
pub fn figures_wide(text: &str) -> f32 {
    let wide: f32 = text.bytes().map(|figure| wide_of(figure) + APART).sum();
    (wide - APART).max(0.0)
}

fn wide_of(figure: u8) -> f32 {
    match figure {
        b'.' | b',' => 0.08,
        b':' => 0.12,
        b' ' => 0.16,
        b'(' | b')' => 0.18,
        b'-' | b'f' | b'x' => 0.38,
        b'/' => 0.42,
        b'a'..=b'e' => 0.50,
        _ => FIGURE,
    }
}

/// The middle of what is round in a letter.
const BOWL: At = [0.25, 0.69];

/// The strokes of a figure, 1 high.
fn figure(digit: u8) -> Vec<Vec<At>> {
    // a part of an oval, in degrees from its top, clockwise
    let oval = |[x, y]: At, [rx, ry]: At, [from, to]: At| -> Vec<At> {
        let steps = 28;
        let turn = |step: i32| (from + (to - from) * step as f32 / steps as f32).to_radians();
        (0..=steps).map(|s| [x + rx * turn(s).sin(), y - ry * turn(s).cos()]).collect()
    };
    let half = FIGURE / 2.0;
    match digit {
        b':' | b'.' | b' ' => Vec::new(),
        b',' => vec![vec![[0.07, 0.93], [0.0, 1.12]]],
        b'-' => vec![vec![[0.02, 0.60], [0.36, 0.60]]],
        b'x' => vec![vec![[0.02, 0.42], [0.36, 0.80]], vec![[0.36, 0.42], [0.02, 0.80]]],
        b'/' => vec![vec![[0.0, 1.06], [0.42, -0.04]]],
        b'(' => vec![oval([0.30, 0.5], [0.30, 0.66], [-32.0, -148.0])],
        b')' => vec![oval([-0.12, 0.5], [0.30, 0.66], [32.0, 148.0])],
        b'#' => vec![
            vec![[0.22, 0.10], [0.11, 0.94]],
            vec![[0.46, 0.10], [0.35, 0.94]],
            vec![[0.04, 0.36], [FIGURE, 0.36]],
            vec![[0.0, 0.68], [0.52, 0.68]],
        ],
        b'a' => vec![oval(BOWL, [0.25, 0.31], [0.0, 360.0]), vec![[0.50, 0.38], [0.50, 1.0]]],
        b'b' => vec![oval(BOWL, [0.25, 0.31], [0.0, 360.0]), vec![[0.0, 0.0], [0.0, 1.0]]],
        b'c' => vec![oval(BOWL, [0.25, 0.31], [52.0, -232.0])],
        b'd' => vec![oval(BOWL, [0.25, 0.31], [0.0, 360.0]), vec![[0.50, 0.0], [0.50, 1.0]]],
        b'e' => {
            let mut path = vec![[0.01, 0.69], [0.50, 0.69]];
            path.extend(oval(BOWL, [0.25, 0.31], [90.0, -226.0]));
            vec![path]
        }
        b'f' => {
            let mut path = oval([0.36, 0.20], [0.20, 0.20], [14.0, -90.0]);
            path.push([0.16, 1.0]);
            vec![path, vec![[0.0, 0.40], [0.34, 0.40]]]
        }
        b'+' => vec![vec![[half, 0.34], [half, 0.86]], vec![[0.02, 0.60], [0.54, 0.60]]],
        b'%' => vec![
            oval([0.12, 0.20], [0.12, 0.17], [0.0, 360.0]),
            oval([0.46, 0.82], [0.12, 0.17], [0.0, 360.0]),
            vec![[0.50, 0.03], [0.08, 0.99]],
        ],
        b'0' => vec![oval([half, 0.5], [half, 0.5], [0.0, 360.0])],
        b'1' => vec![vec![[0.12, 0.17], [0.34, 0.0], [0.34, 1.0]]],
        b'2' => {
            let mut path = oval([half, 0.27], [0.26, 0.27], [-78.0, 128.0]);
            path.extend([[0.01, 1.0], [FIGURE, 1.0]]);
            vec![path]
        }
        b'3' => vec![
            oval([0.27, 0.24], [0.24, 0.24], [-72.0, 180.0]),
            oval([0.27, 0.74], [0.28, 0.26], [0.0, 252.0]),
        ],
        b'4' => vec![vec![[0.42, 1.0], [0.42, 0.0], [0.0, 0.70], [FIGURE, 0.70]]],
        b'5' => {
            let mut path = vec![[0.51, 0.0], [0.10, 0.0], [0.06, 0.45]];
            path.extend(oval([0.27, 0.68], [0.28, 0.32], [-48.0, 236.0]));
            vec![path]
        }
        b'6' => vec![six()],
        b'7' => vec![vec![[0.0, 0.0], [FIGURE, 0.0], [0.18, 1.0]]],
        b'8' => vec![
            oval([half, 0.24], [0.23, 0.24], [0.0, 360.0]),
            oval([half, 0.74], [half, 0.26], [0.0, 360.0]),
        ],
        // a six on its head
        _ => vec![six().into_iter().map(|[x, y]| [FIGURE - x, 1.0 - y]).collect()],
    }
}

fn six() -> Vec<At> {
    let half = FIGURE / 2.0;
    let bend = [[0.45, 0.0], [0.03, 0.30], [0.0, 0.67]];
    let mut path: Vec<At> = (0..=14).map(|step| along(bend, step as f32 / 14.0)).collect();
    path.extend((0..=28).map(|step| {
        let turn = (270.0 - step as f32 / 28.0 * 360.0).to_radians();
        [half + half * turn.sin(), 0.67 - 0.33 * turn.cos()]
    }));
    path
}

/// A line of words over what is drawn, each in its own ink and with the blanks it wants. No box
/// is around it: the window may be see-through, and a box on it is a hole.
#[derive(Default)]
pub struct Words(Vec<(String, Color, bool)>);

impl Words {
    pub fn say(&mut self, text: impl Into<String>, color: Color, bold: bool) {
        self.0.push((text.into(), color, bold));
    }

    pub fn wide(&self) -> i32 {
        self.0.iter().map(|(text, ..)| width::of_text(text)).sum()
    }

    /// The place they take at `at`, in cells: what is drawn is to leave it free.
    pub fn room(&self, [x, y]: At, units: Units) -> [At; 2] {
        let end = x + self.wide() as f32;
        [[x * 2.0 - 2.0, y * units.row], [end * 2.0 + 2.0, (y + 1.0) * units.row]]
    }

    /// Writes them, as much of them as is `seen`, 0 to 1.
    pub fn paint(&self, canvas: &mut Canvas<'_>, [mut x, y]: At, seen: f32) {
        let (bg, ground) = (canvas.theme().panel_bg, canvas.theme().overlay_ground());
        for (text, fg, bold) in &self.0 {
            let ink = TextStyle { fg: fg.faded(ground, 1.0 - seen), bg, bold: *bold };
            canvas.free_text([x, y], text, ink, Anchor::Start);
            x += width::of_text(text) as f32;
        }
    }
}

fn part(alpha: f32) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0) as u8
}

/// The place `t` along the curve from `a` to `c` that bends towards `b`.
fn along([a, b, c]: [At; 3], t: f32) -> At {
    let u = 1.0 - t;
    [0, 1].map(|i| u * u * a[i] + 2.0 * u * t * b[i] + t * t * c[i])
}

/// 1 between two places and 0 further than `soft` out of them, with a soft way between.
pub fn inside([left, right]: At, soft: f32, x: f32) -> f32 {
    let off = (left - x).max(x - right).max(0.0);
    1.0 - between(off, 0.0, soft)
}

/// The part of the way from `a` to `b` that is between `left` and `right`.
pub fn within(a: At, b: At, [left, right]: At) -> Option<[At; 2]> {
    if b[0] <= left || a[0] >= right || b[0] <= a[0] {
        return None;
    }
    let at = |x: f32| [x, a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0])];
    Some([at(a[0].max(left)), at(b[0].min(right))])
}

/// The text in at most `columns`, with "…" where it was longer.
pub fn cut(text: &str, columns: i32) -> String {
    if width::of_text(text) <= columns {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut wide = 0;
    for ch in text.chars() {
        let more = width::of_text(ch.encode_utf8(&mut [0; 4]));
        if wide + more + 1 > columns {
            break;
        }
        wide += more;
        out.push(ch);
    }
    out + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_is_too_long_says_so_in_the_room_it_has() {
        assert_eq!(
            (&*cut("abcd", 4), &*cut("abcde", 4), &*cut("日本語", 5)),
            ("abcd", "abc…", "日本…")
        );
    }

    #[test]
    fn what_is_drawn_in_figures_is_as_wide_as_was_said() {
        for text in ["17:05", "#e0af68", "4711-0815", "(030) 1,5", "27/12 9%+"] {
            assert!(has_figures(text), "{text}");
            let wide = Sketch::default().figures(text, [3.0, 0.0], 10.0, 0.5, Color::DEFAULT);
            assert!((wide - figures_wide(text) * 10.0).abs() < 0.01, "{text}: {wide}");
        }
        let wide = Sketch::default().figures("19x12", [0.0; 2], 1.0, 0.1, Color::DEFAULT);
        assert!((wide - figures_wide("19x12")).abs() < 0.01);
        for text in ["12 kg", "#E0AF68", "2*3", "é"] {
            assert!(!has_figures(text), "{text}");
        }
    }

    #[test]
    fn a_stroke_goes_on_from_the_one_that_ended_there() {
        let mut sketch = Sketch::default();
        let white = Color::rgb(255, 255, 255);
        for [from, to] in [[0.0, 2.0], [2.000_001, 5.0], [5.0, 6.0], [8.0, 9.0]] {
            sketch.stroke([from, 1.0], [to, 1.0], 0.5, white, 0.5);
        }
        sketch.disc([9.0, 1.0], 1.0, white, 1.0);
        sketch.stroke([9.0, 1.0], [9.5, 1.0], 0.5, white, 0.5);
        let lines = sketch.marks.iter().filter(|mark| mark.kind == MarkKind::Line);
        let lines: Vec<_> = lines.map(|line| (line.a, line.b, line.joined)).collect();
        assert_eq!(lines[..3], [(0, 1, false), (1, 2, true), (2, 3, true)]);
        assert_eq!(lines[3..], [(4, 5, false), (7, 8, false)]);
    }

    #[test]
    fn a_trace_is_cut_where_its_place_ends() {
        let cut = |from: f32, to: f32| within([from, 0.0], [to, to - from], [10.0, 20.0]);
        assert_eq!(cut(12.0, 14.0), Some([[12.0, 0.0], [14.0, 2.0]]));
        assert_eq!(cut(8.0, 12.0), Some([[10.0, 2.0], [12.0, 4.0]]));
        assert_eq!(cut(18.0, 24.0), Some([[18.0, 0.0], [20.0, 2.0]]));
        assert_eq!((cut(2.0, 9.0), cut(21.0, 25.0), cut(15.0, 15.0)), (None, None, None));
    }
}
