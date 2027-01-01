//! What the drawings are put together from: points and marks added together.

use qxtui::Color;
use qxtui::core::canvas::Canvas;
use qxtui::render::drawing::{Mark, MarkKind, Marks, Measure, Points, Units};
use qxtui::render::{Anchor, TextStyle, width};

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
    words: Vec<[At; 2]>,
}

pub type At = [f32; 2];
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
        self.dots = !canvas.has_shapes();
        self.ground = canvas.theme().overlay_ground();
        self.points.clear();
        self.marks.clear();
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

    /// Words are to stand there: what is drawn has to ask [`Sketch::open`].
    pub fn leave(&mut self, room: [At; 2]) {
        self.words.push(room);
    }

    /// Where the first ones do.
    pub fn words(&self) -> Option<[At; 2]> {
        self.words.first().copied()
    }

    /// How much of a line may be seen at a place, 0 to 1: it makes way for words, and softly.
    pub fn open(&self, at: At) -> f32 {
        self.words.iter().map(|words| self.beside(at, *words)).fold(1.0, f32::min)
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
        self.marks.push(mark);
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

    pub fn disc(&mut self, at: At, radius: f32, color: Color, alpha: f32) {
        self.glow(at, radius, 0.0, color, alpha);
    }

    /// Light around a place, fading to nothing `reach` further out than `radius`.
    pub fn glow(&mut self, at: At, radius: f32, reach: f32, color: Color, alpha: f32) {
        let at = self.point(at);
        let (alpha, soft) = (part(alpha), (reach * 8.0) as u8);
        self.mark(Mark { alpha, soft, ..Mark::disc(at, Measure::fixed(radius.max(0.0)), color) });
    }

    /// Light that falls along a row from its left end and is lost towards the other: what is
    /// chosen lies in it, and nothing around it is covered.
    pub fn beam(&mut self, [from, to]: At, y: f32, high: f32, color: Color, alpha: f32) {
        // one over the other, each a little shorter: no joint shows, and no end
        let layers = 20;
        for layer in 1..=layers {
            let part = layer as f32 / layers as f32;
            let end = from + high / 2.0 + (to - from) * part * part;
            self.line([from + high / 2.0, y], [end, y], high, color, alpha / layers as f32);
        }
    }

    /// A line through all of the points.
    fn path(&mut self, points: &[At], width: f32, color: Color) {
        for pair in points.windows(2) {
            self.stroke(pair[0], pair[1], width, color, 1.0);
        }
    }

    /// A number or a time in thin round figures `high` units high, its first corner at `at`.
    /// Answers how wide it is.
    pub fn figures(&mut self, text: &str, at: At, high: f32, wide: f32, color: Color) -> f32 {
        let mut x = at[0];
        for digit in text.bytes() {
            if digit == b':' {
                for y in [0.30, 0.74] {
                    self.disc([x + high * 0.06, at[1] + y * high], wide * 0.75, color, 1.0);
                }
                x += high * 0.32;
                continue;
            }
            for path in figure(digit - b'0') {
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
            x += high * (FIGURE + 0.20);
        }
        x - at[0] - high * 0.20
    }
}

/// How wide a figure is that is 1 high.
const FIGURE: f32 = 0.56;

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
        0 => vec![oval([half, 0.5], [half, 0.5], [0.0, 360.0])],
        1 => vec![vec![[0.12, 0.17], [0.34, 0.0], [0.34, 1.0]]],
        2 => {
            let mut path = oval([half, 0.27], [0.26, 0.27], [-78.0, 128.0]);
            path.extend([[0.01, 1.0], [FIGURE, 1.0]]);
            vec![path]
        }
        3 => vec![
            oval([0.27, 0.24], [0.24, 0.24], [-72.0, 180.0]),
            oval([0.27, 0.74], [0.28, 0.26], [0.0, 252.0]),
        ],
        4 => vec![vec![[0.42, 1.0], [0.42, 0.0], [0.0, 0.70], [FIGURE, 0.70]]],
        5 => {
            let mut path = vec![[0.51, 0.0], [0.10, 0.0], [0.06, 0.45]];
            path.extend(oval([0.27, 0.68], [0.28, 0.32], [-48.0, 236.0]));
            vec![path]
        }
        6 => vec![six()],
        7 => vec![vec![[0.0, 0.0], [FIGURE, 0.0], [0.18, 1.0]]],
        8 => vec![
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

    pub fn paint(&self, canvas: &mut Canvas<'_>, [mut x, y]: At) {
        let bg = canvas.theme().panel_bg;
        for (text, fg, bold) in &self.0 {
            let ink = TextStyle { fg: *fg, bg, bold: *bold };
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

/// The part of the way from `a` to `b` that is between `left` and `right`.
pub fn within(a: At, b: At, [left, right]: At) -> Option<[At; 2]> {
    if b[0] <= left || a[0] >= right || b[0] <= a[0] {
        return None;
    }
    let at = |x: f32| [x, a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0])];
    Some([at(a[0].max(left)), at(b[0].min(right))])
}

#[cfg(test)]
mod tests {
    use super::*;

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
