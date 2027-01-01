//! The field of lines on the screen, as pulsars are drawn: what stands in front hides what is
//! behind it. Nothing is filled for that, since the window may be see-through: a line is only
//! drawn where it shows.

use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind};
use qxtui::{Color, Point, Rect};

use super::head::MARGIN;
use super::ink::{ago, bytes, clock, day, heat, long, warmth};
use super::ridges::{LINES, Ridges, height};
use super::sketch::{At, Sketch, Words};
use super::{BEAT, Pulse, endless};
use crate::body::{Load, MOST, REST};
use crate::diagnosis::Kind;

/// Seconds a beat's wave takes from the front to the back.
const WAVE: f32 = 1.1;
/// Steps in which the light changes along a line, by how high it is, how near to its ends, how
/// free of the one in front, which way it faces, and how near to what is chosen. No finer than one
/// sees: each step is a piece more.
const STEPS: [f32; 5] = [64.0, 40.0, 24.0, 20.0, 8.0];
/// How far one goes across from one place of a line to the next: pixels, or dots where those are
/// all there is. However wide the field is, a hill needs no more places than the most.
const PIECE: f32 = 3.0;
const DOTS: f32 = 0.62;
const MOST_PLACES: usize = 640;
/// How much of the width the nearest line has.
const WIDE: f32 = 0.94;
/// Dots between the first two lines where dots are all there is: closer together they are a fog.
const APART: f32 = 8.0;
/// From how near to the line in front of it a line fades, and where it is gone, in units: on a
/// slope many come so close together that they would be one patch. For fine lines and for dots.
const CROWDED: [[f32; 2]; 2] = [[1.5, 0.25], [3.6, 1.4]];
/// Ages that are written beside the lines, in seconds, as far as there is room.
const AGES: [f32; 8] = [5.0, 10.0, 20.0, 30.0, 45.0, 60.0, 75.0, 90.0];

#[derive(Default)]
pub struct FieldView {
    sketch: Sketch,
    ridges: Ridges,
    /// Those of the past, while that is shown.
    then: Option<Ridges>,
    /// What is said of programs above it, and where, in cells.
    told: Vec<(Rect, Arc<str>)>,
    /// The program of the line the pointer is on.
    said: Option<Arc<str>>,
    /// When the last beat began that left a line, and when the field last moved.
    since: f64,
    last: f64,
    /// How far it is to the next beat, 0 to 1: so far the lines have moved back.
    moved: f32,
    pointed: Option<Spot>,
    horizon: Vec<f32>,
    /// Where the pointer is, in units, and where the camera is on its way to following it.
    pointer: Option<At>,
    look: At,
    plan: Option<Plan>,
    /// How large a pixel is, in units.
    pixel: f32,
}

impl Styled for FieldView {}

pub enum FieldEvent {
    Choose(Arc<str>),
}

/// What the pointer is on: a program, and how far back on the field, 0 for the first line.
struct Spot {
    name: Arc<str>,
    depth: f32,
}

/// What a program did where the pointer is.
struct Found<'a> {
    name: &'a Arc<str>,
    beats: f32,
    ago: f32,
    /// The top of its hill there.
    top: At,
}

/// A colour, and how much of what is behind it is hidden.
type Ink = (Color, f32);

/// A straight piece of a line, in the ink it has at its end.
struct Run {
    from: At,
    to: At,
    ink: Ink,
    /// It has that from its beginning on.
    even: bool,
}

/// The field as a camera sees it that stands before it and a little above, in units. All of it is
/// one rule: what is `scale` as large is also that much nearer to where everything vanishes.
#[derive(Clone, Copy, Debug)]
struct Plan {
    size: At,
    /// Where the nearest line is, and the line of the horizon.
    front: f32,
    horizon: f32,
    /// How high the front line may rise.
    tall: f32,
    /// How large the last line looks beside the first.
    far: f32,
    /// How far the camera is to the side; it turns about the nearest line, which stays.
    aside: f32,
    /// How many lines there are from the first to the last.
    lines: f32,
}

impl Plan {
    /// `look` is where the camera has moved to, across and up, -1 to 1.
    fn of([w, h]: At, row: f32, dots: bool, look: At) -> Self {
        let tall = (h * 0.44).min(w * 0.26);
        // under it a row for the names, and an empty one
        let front = h - row * 2.4;
        let far = if dots { 0.60 } else { 0.40 };
        // the last line may have a peak too
        let back = tall * far * (1.05 - 0.45 * look[1]) + 1.0;
        let horizon = front - (front - back) / (1.0 - far);
        let lines = match dots {
            true => ((front - horizon) * (1.0 / far - 1.0) / APART).clamp(6.0, LINES as f32),
            false => LINES as f32,
        };
        Self { size: [w, h], front, horizon, tall, far, aside: look[0] * w * 0.16, lines }
    }

    /// How far back something is that looks so large.
    fn depth(self, scale: f32) -> f32 {
        (1.0 / scale - 1.0) / (1.0 / self.far - 1.0)
    }

    /// How large something looks that is so far back, 0 to 1.
    fn scale(self, depth: f32) -> f32 {
        1.0 / (1.0 + depth * (1.0 / self.far - 1.0))
    }

    fn base(self, scale: f32) -> f32 {
        self.horizon + (self.front - self.horizon) * scale
    }

    fn x(self, along: f32, scale: f32) -> f32 {
        let [w, _] = self.size;
        w * 0.5 + (along - 0.5) * w * WIDE * scale + self.aside * (1.0 - scale)
    }

    /// Which place along the lines is at `x`.
    fn along(self, x: f32, scale: f32) -> f32 {
        let [w, _] = self.size;
        (x - w * 0.5 - self.aside * (1.0 - scale)) / (w * WIDE * scale) + 0.5
    }
}

impl FieldView {
    fn draw(&mut self, app: &Pulse, theme: &Theme, plan: Plan) {
        let accent = theme.accent;
        let quiet = theme.dim.mix(theme.text, 0.45).mix(accent, 0.45);
        let now = app.time();
        let dots = self.sketch.dots();
        let piece = if dots { DOTS } else { PIECE * self.pixel };
        let columns = ((plan.size[0] / piece) as usize).clamp(1, MOST_PLACES);
        self.horizon.clear();
        self.horizon.resize(columns + 1, f32::INFINITY);
        let marked = self.marked(app).and_then(|name| self.shown().place(name));
        let ridges = self.then.as_ref().unwrap_or(&self.ridges);
        // the colour by how high it is: mixed once, not for each piece of each line
        let colors: Vec<Color> = (0..=STEPS[0] as u32)
            .map(|step| {
                let high = step as f32 / STEPS[0];
                // rising is what is hot, not being in front
                let hot = heat(theme, REST + high * high * (MOST - REST) * 2.4);
                quiet.mix(hot, (high * 2.6).min(1.0))
            })
            .collect();
        if !dots {
            // the fire of a loud program lights what is around it
            for load in app.body.loads.iter().filter(|load| load.beats() >= 4.0) {
                let Some(place) = ridges.place(&load.name) else { continue };
                let strong = height(load.beats());
                let top = plan.front - sample(&ridges.live, place) * plan.tall;
                let light = strong * (0.13 + 0.12 * app.heart.felt(now));
                let color = heat(theme, REST + load.beats() * 2.4);
                self.sketch.glow([plan.x(place, 1.0), top], 1.0, 8.0 + 22.0 * strong, color, light);
            }
        }

        let behind = ridges.lines.iter().enumerate();
        let depth = |index| (index as f32 + self.moved) / plan.lines;
        let behind = behind.map(|(index, line)| (&line.heights, depth(index)));
        let behind = behind.take_while(|(_, depth)| *depth < 1.0);
        for (line, depth) in std::iter::once((&ridges.live, 0.0)).chain(behind) {
            let scale = plan.scale(depth);
            let near = (scale - plan.far) / (1.0 - plan.far);
            let swell = app.heart.felt(now - f64::from(depth * WAVE)) * near;
            // each beat runs through the ground, away from the one who looks
            let tall = plan.tall * scale;
            let base = plan.base(scale) - tall * 0.05 * swell;
            let tall = tall * (1.0 + 0.09 * swell);
            let far = near.powf(if dots { 0.55 } else { 0.9 });
            let thick = 0.62 * scale;
            // The ridges catch the light, the flats lie in the dark, and the ends are lost in it.
            // By steps, so that what looks the same is one line.
            let shade = |steps: [u16; 5]| {
                let color = colors[usize::from(steps[0]).min(colors.len() - 1)];
                let [high, edge, free, side, lit] =
                    [0, 1, 2, 3, 4].map(|i| f32::from(steps[i]) / STEPS[i]);
                let color = if lit > 0.0 { color.mix(accent, lit) } else { color };
                let flat = if dots { 0.42 } else { 0.30 };
                let light = flat + (1.0 - flat) * (high * 3.2).min(1.0) + 0.30 * swell;
                // it comes from the left: one side of a hill is bright, the other in the shade
                let light = light * (0.45 + 0.90 * side);
                let light = light + (light.max(0.85) - light) * lit;
                (color, (far * light).min(1.0) * edge * edge * (3.0 - 2.0 * edge) * free)
            };
            let mut inked: Option<([u16; 5], Ink)> = None;
            let mut last: Option<(At, f32)> = None;
            let mut run: Option<Run> = None;
            // the same columns for every line, so that they can hide each other
            let column = |along: f32| plan.x(along, scale) / plan.size[0] * columns as f32;
            let seen = column(0.0).max(0.0) as usize..=(column(1.0) as usize + 1).min(columns);
            for column in seen {
                let x = plan.size[0] * column as f32 / columns as f32;
                let along = plan.along(x, scale);
                if !(0.0..=1.0).contains(&along) {
                    last = None;
                    continue;
                }
                let high = sample(line, along);
                let to = [x, base - high * tall];
                // how far it stands out over all that is in front
                let above = self.horizon[column] - to[1];
                self.horizon[column] = self.horizon[column].min(to[1]);
                // across the line, not straight up: on a slope they are closer than they look
                let slope = last.map_or(0.0, |(from, _)| (to[1] - from[1]) / (to[0] - from[0]));
                let level = 1.0 / (1.0 + slope * slope).sqrt();
                let [near, gone] = CROWDED[usize::from(dots)];
                let gap = above * level;
                let free = ((gap - gone) / (near - gone)).clamp(0.0, 1.0);
                let free = free * self.sketch.open(to);
                let clear = above - 0.2;
                let before = last.replace((to, clear));
                let Some((from, was_clear)) = before else { continue };
                if clear <= 0.0 && was_clear <= 0.0 {
                    continue;
                }
                // where it goes behind another it ends right there, not a column before
                let cut = |a: At, b: At, inside: f32, outside: f32| {
                    let part = (inside / (inside - outside)).clamp(0.0, 1.0);
                    [0, 1].map(|i| a[i] + (b[i] - a[i]) * part)
                };
                let (from, to) = match (was_clear > 0.0, clear > 0.0) {
                    (true, false) if was_clear.is_finite() => {
                        (from, cut(from, to, was_clear, clear))
                    }
                    (false, true) if clear.is_finite() => (cut(to, from, clear, was_clear), to),
                    _ => (from, to),
                };
                let edge = (along.min(1.0 - along) / 0.16).min(1.0);
                let lit = marked.map_or(0.0, |place| (0.023 - (along - place).abs()) / 0.008);
                let side = 0.5 - 0.5 * slope * level;
                let parts = [high, edge, free, side, lit.clamp(0.0, 1.0)];
                let look = [0, 1, 2, 3, 4].map(|i| (parts[i] * STEPS[i] + 0.5) as u16);
                let ink = match inked {
                    Some((same, ink)) if same == look => ink,
                    _ => shade(look),
                };
                inked = Some((look, ink));
                run = Some(match run {
                    // what goes straight on is one line
                    Some(run)
                        if run.to == from
                            && run.even
                            && run.ink == ink
                            && straight(run.from, from, to) =>
                    {
                        Run { to, ..run }
                    }
                    Some(run) if run.to == from => {
                        self.sketch.stroke(run.from, run.to, thick, run.ink.0, run.ink.1);
                        Run { from, to, ink, even: run.ink == ink }
                    }
                    gone => {
                        if let Some(Run { from, to, ink, .. }) = gone {
                            self.sketch.stroke(from, to, thick, ink.0, ink.1);
                        }
                        // it comes out from behind another as softly as it goes there
                        self.sketch.stroke(from, from, thick, ink.0, 0.0);
                        Run { from, to, ink, even: false }
                    }
                });
            }
            if let Some(Run { from, to, ink, .. }) = run {
                self.sketch.stroke(from, to, thick, ink.0, ink.1);
            }
        }
        if dots {
            // a character has one colour, that of what was drawn last: the nearest line's
            self.sketch.turn_over();
        }
    }

    /// The lines that are seen: those of now, or of the past.
    fn shown(&self) -> &Ridges {
        self.then.as_ref().unwrap_or(&self.ridges)
    }

    /// The program the pointer is on, else the one that is chosen in the list.
    fn marked<'a>(&'a self, app: &'a Pulse) -> Option<&'a Arc<str>> {
        let pointed = self.pointed.as_ref().map(|spot| &spot.name);
        self.said.as_ref().or(pointed).or(app.chosen.as_ref())
    }

    /// What is wrong, a line each. Nothing is said while the past is shown: it is said of now.
    fn tell(&mut self, app: &Pulse, canvas: &Canvas<'_>) -> Vec<(Words, At)> {
        let theme = canvas.theme();
        self.told.clear();
        let findings = app.findings.iter().filter(|_| app.then().is_none());
        let mut lines = Vec::new();
        for (row, finding) in (1..).zip(findings) {
            let name = &finding.name;
            let (what, how, hot) = match finding.kind {
                Kind::Full(left) => {
                    ("memory is nearly full, mostly of", format!("{} left", bytes(left)), 1.0)
                }
                Kind::Fever(heat, minutes) => (
                    "the processor runs hot from",
                    format!("{heat:.0}° for {}", long(minutes)),
                    1.0,
                ),
                Kind::Stuck(minutes) => {
                    ("keeps a whole thread busy", format!("for {}", long(minutes)), 0.7)
                }
                Kind::Loud(beats, usual) => {
                    let usual = usual.max(0.0).ceil();
                    ("is much louder than usual", format!("+{beats:.0}, else +{usual:.0}"), 0.7)
                }
                Kind::Grows(more, minutes) => {
                    let more = format!("+{} in {}", bytes(more), long(minutes));
                    ("takes more and more memory", more, 0.45)
                }
                Kind::Stutters(times) => {
                    ("stutters again and again", format!("{times} times in 5 min"), 0.6)
                }
                Kind::Restless(beats, minutes) => {
                    ("never rests", format!("+{beats:.0} for {}", long(minutes)), 0.3)
                }
            };
            let lit = self.marked(app) == Some(name);
            let of = if lit { theme.accent } else { theme.text };
            let mut words = Words::default();
            // it is the machine that is full or hot, and the program why
            if matches!(finding.kind, Kind::Full(_) | Kind::Fever(..)) {
                words.say(format!("{what} "), theme.dim, false);
                words.say(format!("{name}  "), of, false);
            } else {
                words.say(format!("{name} "), of, false);
                words.say(format!("{what}  "), theme.dim, false);
            }
            words.say(how, warmth(theme, hot), true);
            if let Some(with) = &finding.with {
                words.say("  while ", theme.dim, false);
                words.say(format!("{with} "), theme.text, false);
                words.say("is busy", theme.dim, false);
            }
            if MARGIN + words.wide() <= canvas.width() {
                self.told.push((Rect::new(MARGIN, row, words.wide(), 1), name.clone()));
                lines.push((words, [MARGIN as f32, row as f32]));
            }
        }
        lines
    }

    /// Finds the program under the pointer, on the ground at that depth, and which beat's.
    fn point(&mut self) {
        let (Some([x, y]), Some(plan)) = (self.pointer, self.plan) else { return };
        let scale = (y - plan.horizon) / (plan.front - plan.horizon);
        let scale = scale.clamp(plan.far, 1.0);
        let name = self.shown().at(plan.along(x, scale)).filter(|_| self.said.is_none()).cloned();
        self.pointed = name.map(|name| Spot { name, depth: plan.depth(scale) });
    }

    /// What was at that depth. Between two lines it is between both: the lines move on under the
    /// pointer, and what it finds must not jump from one to the next.
    fn found(&self, app: &Pulse, plan: Plan) -> Option<Found<'_>> {
        let Spot { name, depth } = self.pointed.as_ref().filter(|spot| spot.depth > 0.0)?;
        let ridges = self.shown();
        let place = ridges.place(name)?;
        let line = |index: usize| {
            let line = ridges.lines.get(index).filter(|line| line.at.is_finite())?;
            let ago = (app.time() - line.at) as f32;
            Some([sample(&line.heights, place), line.adds(name), ago])
        };
        let back = depth * plan.lines - self.moved;
        let (from, to, part) = if back > 0.0 {
            (line(back as usize)?, line(back as usize + 1)?, back.fract())
        } else {
            let beats = app.load(name).map_or(0.0, Load::beats);
            let live = [sample(&ridges.live, place), beats, 0.0];
            (live, line(0)?, 1.0 + back / self.moved.max(1e-3))
        };
        let [high, beats, ago] = [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * part);
        let scale = plan.scale(*depth);
        let top = [plan.x(place, scale), plan.base(scale) - high * plan.tall * scale];
        Some(Found { name, beats, ago, top })
    }

    /// Says it beside the hill. Answers the words and where they stand, in cells.
    fn words(found: &Found<'_>, canvas: &Canvas<'_>) -> (Words, At) {
        let (theme, units) = (canvas.theme(), canvas.units());
        let beats = found.beats;
        let told = match beats {
            9.95.. => format!("+{beats:.0}  "),
            0.05.. => format!("+{beats:.1}  "),
            _ => "still  ".to_owned(),
        };
        let mut words = Words::default();
        words.say(format!("{}  ", found.name), theme.text, false);
        words.say(told, heat(theme, REST + beats * 2.2), true);
        words.say(ago(found.ago), theme.dim, false);
        let ([x, y], wide) = (units.cells(found.top), words.wide() as f32);
        let room = canvas.width() as f32 - MARGIN as f32;
        let x = if x + 4.0 + wide <= room { x + 4.0 } else { (x - 4.0 - wide).max(0.0) };
        let at = [x, (y - 0.5).max(0.0)];
        // where a word can only stand in whole cells, what makes way for it has to know which
        (words, if canvas.has_shapes() { at } else { at.map(f32::round) })
    }

    /// How long ago the lines are, where they end: the field is a record, and this its ruler.
    fn paint_ages(&self, app: &Pulse, canvas: &mut Canvas<'_>, plan: Plan) {
        let (theme, units) = (canvas.theme(), canvas.units());
        let mut ages = AGES.into_iter().peekable();
        let (mut before, mut above) = ([0.0, 0.0], f32::INFINITY);
        for (index, line) in self.shown().lines.iter().enumerate() {
            let here = [(app.time() - line.at) as f32, index as f32 + self.moved];
            if !here[0].is_finite() || here[1] > plan.lines {
                break;
            }
            while let Some(age) = ages.next_if(|age| *age <= here[0]) {
                // between two beats too, so that it moves as the lines do
                let part = (age - before[0]) / (here[0] - before[0]).max(1e-3);
                let depth = (before[1] + (here[1] - before[1]) * part) / plan.lines;
                let scale = plan.scale(depth);
                let [x, y] = units.cells([plan.x(1.0, scale), plan.base(scale)]);
                let (x, y) = (x + 0.5, y - 0.5);
                let text = format!("{age:.0} s");
                let fits = x + width::of_text(&text) as f32 <= canvas.width() as f32;
                let ends = [x, x + width::of_text(&text) as f32];
                let free =
                    ends.iter().all(|x| self.sketch.open([x * 2.0, plan.base(scale)]) == 1.0);
                if above - y < 1.4 || !fits || !free {
                    continue;
                }
                above = y;
                let fg = theme.dim.mix(theme.faint, depth * 0.5);
                let ink = TextStyle { fg, bg: theme.panel_bg, bold: false };
                canvas.free_text([x, y], &text, ink, Anchor::Start);
            }
            before = here;
        }
    }

    /// The names of what rises, along the front.
    fn paint_names(&self, app: &Pulse, canvas: &mut Canvas<'_>, plan: Plan) {
        let theme = canvas.theme();
        let (units, y) = (canvas.units(), canvas.height() as f32 - 2.0);
        let marked = self.marked(app);
        let mut loads: Vec<_> = app.body.loads.iter().filter(|l| l.beats() >= 0.25).collect();
        loads.sort_by(|a, b| b.share.total_cmp(&a.share));
        if let Some(load) = marked.and_then(|name| app.load(name)) {
            loads.insert(0, load);
        }
        let mut taken: Vec<[f32; 2]> = Vec::new();
        for load in loads {
            let Some(place) = self.shown().place(&load.name) else { continue };
            let lit = marked == Some(&load.name);
            let number = format!(" {:.0}", load.beats());
            let number = if load.beats() >= 0.95 { number } else { String::new() };
            let columns = (width::of_text(&load.name) + width::of_text(&number)) as f32;
            let middle = units.cells([plan.x(place, 1.0), 0.0])[0];
            let left =
                (middle - columns / 2.0).clamp(0.0, (canvas.width() as f32 - columns).max(0.0));
            // a little beside its hill is better than no name
            let free = |left: &f32| {
                let inside = *left >= 0.0 && *left + columns <= canvas.width() as f32;
                let apart = |t: &[f32; 2]| *left >= t[1] + 2.0 || *left + columns <= t[0] - 2.0;
                inside && taken.iter().all(apart)
            };
            let mut beside = (0..=6).flat_map(|off| [left + off as f32, left - off as f32]);
            let Some(left) = beside.find(free) else { continue };
            taken.push([left, left + columns]);
            let strong = height(load.beats());
            let ink = |fg, bold| TextStyle { fg, bg: theme.panel_bg, bold };
            let fg = theme.dim.mix(theme.text, (strong * 3.0).min(1.0));
            let fg = if lit { theme.accent } else { fg };
            canvas.free_text([left, y], &load.name, ink(fg, false), Anchor::Start);
            if !number.is_empty() {
                let at = [left + width::of_text(&load.name) as f32, y];
                let color = heat(theme, REST + load.beats() * 2.2);
                canvas.free_text(at, &number, ink(color, true), Anchor::Start);
            }
        }
    }
}

/// The height between two samples, on a curve through all of them: a straight way from one to the
/// next would give a hill corners.
fn sample(heights: &[f32], along: f32) -> f32 {
    let last = heights.len() - 1;
    let at = (along * heights.len() as f32 - 0.5).clamp(0.0, last as f32);
    let index = at as usize;
    let part = at - index as f32;
    let [a, b, c, d] = match heights.get(index.wrapping_sub(1)..index + 3) {
        Some(&[a, b, c, d]) => [a, b, c, d],
        _ => [index.saturating_sub(1), index, index + 1, index + 2].map(|n| heights[n.min(last)]),
    };
    let bend = (2.0 * a - 5.0 * b + 4.0 * c - d) + (3.0 * (b - c) + d - a) * part;
    b + 0.5 * part * ((c - a) + bend * part)
}

/// Whether `b` lies as good as on the way from `a` to `c`.
fn straight(a: At, b: At, c: At) -> bool {
    let part = (b[0] - a[0]) / (c[0] - a[0]).max(0.01);
    (a[1] + (c[1] - a[1]) * part - b[1]).abs() < 0.022
}

impl Widget<Pulse> for FieldView {
    type Event = FieldEvent;

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn mounted(&mut self, cx: &mut Cx<'_, Pulse, FieldEvent>) {
        cx.ui.animate(BEAT, 0.0, 1.0, endless());
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, FieldEvent>) {
        self.pixel = 2.0 / cx.ui.cell_pixels().w.max(1) as f32;
    }

    fn animate(&mut self, cx: &mut Cx<'_, Pulse, FieldEvent>, _key: u32, _value: f32) {
        let now = cx.ui.clock_mut().now().as_secs_f64();
        cx.app.beat(now);
        // the lines of now go on, also while the past is shown
        let (body, heart) = cx.app.live();
        let last = heart.beats().next_back().map(|beat| beat.at);
        if let Some(at) = last.filter(|&at| at > self.since) {
            self.since = at;
            self.ridges.beat(&body.loads, at);
        }
        let seconds = (now - self.last).clamp(0.0, 0.25) as f32;
        self.last = now;
        self.ridges.step(&body.loads, seconds);
        if let Some(then) = cx.app.then() {
            let fresh = self.then.is_none();
            let ridges = self.then.get_or_insert_default();
            let beats = cx.app.heart.beats().rev().map(|beat| beat.at);
            let loads = |at| {
                let kept = then.tape.frame(at).map(|frame| frame.loads).unwrap_or_default();
                kept.into_iter().filter(|kept| kept.share > 0.0004).map(Load::kept).collect()
            };
            ridges.recall(beats.filter(|at| *at <= then.at), loads);
            // under one's hand it follows at once, and there is nothing to rise from at first
            let hurry = if then.held { 5.0 } else { 1.0 };
            ridges.step(&cx.app.body.loads, if fresh { 60.0 } else { seconds * hurry });
        } else {
            self.then = None;
        }
        // it never stands still: a line is back by one just as the next one comes
        self.moved = cx.app.heart.between(cx.app.time());
        // the camera is never quite still, and leans to where the pointer is
        let drift = |every: f64| (now / every * std::f64::consts::TAU).sin() as f32;
        let to = match (self.pointer, self.plan) {
            (Some([x, y]), Some(plan)) => {
                [1.0 - 2.0 * x / plan.size[0], 1.0 - 2.0 * y / plan.size[1]]
            }
            _ => [0.55 * drift(41.0), 0.35 * drift(67.0)],
        };
        let part = 1.0 - (-seconds * 2.2).exp();
        self.look = [0, 1].map(|i| self.look[i] + (to[i].clamp(-1.0, 1.0) - self.look[i]) * part);
        self.point();
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, FieldEvent>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            self.pointer = Some(cx.ui.units_at(event));
            let cell = Point::new(event.x - cx.ui.rect().x, event.y - cx.ui.rect().y);
            let told = self.told.iter().find(|(rect, _)| rect.contains(cell.x, cell.y));
            self.said = told.map(|(_, name)| name.clone());
            self.point();
        }
        false
    }

    fn pointer_left(&mut self, _cx: &mut Cx<'_, Pulse, FieldEvent>, _to: WidgetId) {
        self.pointer = None;
        self.pointed = None;
        self.said = None;
    }

    fn click(&mut self, cx: &mut Cx<'_, Pulse, FieldEvent>, _at: Point) {
        if let Some(name) = self.said.as_ref().or(self.pointed.as_ref().map(|spot| &spot.name)) {
            cx.ui.emit(FieldEvent::Choose(name.clone()));
        }
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let units = canvas.units();
        self.sketch.begin(canvas);
        let dots = self.sketch.dots();
        // dots can only jump from place to place: there the camera stands still
        let look = if dots { [0.0, 0.0] } else { self.look };
        let plan = Plan::of(units.of(w, h), units.row, dots, look);
        self.plan = Some(plan);
        let told = self.tell(cx.app, canvas);
        told.iter().for_each(|(words, at)| self.sketch.leave(words.room(*at, units)));
        let found = self.found(cx.app, plan);
        let words = found.map(|found| (Self::words(&found, canvas), found.top));
        if let Some(((words, at), _)) = &words {
            self.sketch.leave(words.room(*at, units));
        }
        self.draw(cx.app, theme, plan);
        if let Some(then) = cx.app.then() {
            // what is not now says so, as large as the rate
            let at = [units.of(MARGIN, 0)[0], units.row * 1.2];
            let high = units.row * 2.2;
            let time = clock(cx.app.zone.show(then.at));
            self.sketch.figures(&time, at, high, (high * 0.05).max(0.5), theme.accent);
        }
        if let Some(((words, [x, _]), top)) = &words {
            // a thread from the hill to what is said of it
            let side = if units.cells(*top)[0] < *x { 1.0 } else { -1.0 };
            let to = if side > 0.0 { x * 2.0 - 3.0 } else { (x + words.wide() as f32) * 2.0 + 3.0 };
            self.sketch.line([top[0] + side * 2.0, top[1]], [to, top[1]], 0.3, theme.accent, 0.6);
            self.sketch.glow(*top, 0.8, 5.0, theme.accent, 0.4);
            self.sketch.disc(*top, 0.9, theme.accent, 1.0);
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, h), self.sketch.drawn(), still, theme.panel_bg);
        self.paint_ages(cx.app, canvas, plan);
        self.paint_names(cx.app, canvas, plan);
        if let Some(then) = cx.app.then() {
            let (then, now) = (cx.app.zone.show(then.at), cx.app.zone.show(cx.app.seen()));
            let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
            let back = ago((cx.app.seen() - cx.app.time()) as f32);
            let x = MARGIN + canvas.text(MARGIN, 4, day(then, now), ink(theme.text)) + 2;
            canvas.text(x, 4, &back, ink(theme.dim));
        }
        told.into_iter().chain(words.map(|(words, _)| words)).for_each(|(words, at)| {
            words.paint(canvas, at);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_through_its_samples_without_a_corner() {
        let heights: Vec<f32> = (0..40).map(|n| (-((n - 20) as f32 / 3.4).powi(2)).exp()).collect();
        let at = |place: f32| sample(&heights, (place + 0.5) / 40.0);
        for (n, high) in heights.iter().enumerate() {
            assert!((at(n as f32) - high).abs() < 1e-4);
        }
        for step in 0..390 {
            let place = step as f32 * 0.1;
            let hill = (-((place - 20.0) / 3.4).powi(2)).exp();
            assert!((at(place) - hill).abs() < 0.004, "{place}: {} for {hill}", at(place));
        }
        assert_eq!((sample(&heights, 0.0), sample(&heights, 1.0)), (heights[0], heights[39]));
    }

    #[test]
    fn the_field_vanishes_into_the_distance_and_the_front_stays() {
        for look in [[0.0, 0.0], [1.0, -1.0], [-1.0, 1.0]] {
            let plan = Plan::of([200.0, 120.0], 4.0, false, look);
            assert!((plan.scale(0.0), plan.base(1.0)) == (1.0, plan.front));
            assert!((plan.scale(1.0) - plan.far).abs() < 1e-5);
            // equal steps back look smaller and smaller
            let bases: Vec<f32> =
                (0..=10).map(|step| plan.base(plan.scale(step as f32 / 10.0))).collect();
            let steps: Vec<f32> = bases.windows(2).map(|pair| pair[0] - pair[1]).collect();
            assert!(steps.windows(2).all(|pair| pair[0] > pair[1] && pair[1] > 0.0));
            assert!(bases[10] - plan.tall * plan.far > -8.0, "a peak at the back fits: {bases:?}");
            let name = 200.0 * (0.5 - 0.2 * WIDE);
            assert!((plan.x(0.3, 1.0) - name).abs() < 1e-3, "names stay in place");
            for scale in [1.0, 0.7, plan.far] {
                assert!((plan.along(plan.x(0.3, scale), scale) - 0.3).abs() < 1e-4);
            }
        }
    }
}
