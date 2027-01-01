//! The top of the screen: the rate in large thin figures, the trace of the beats beside it, and
//! under both what the rate is made of. At the right the other vital signs.

use std::hash::{DefaultHasher, Hash, Hasher};

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Styled, View, Widget};
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::{Color, Rect};

use super::ink::{bytes, heat};
use super::sketch::{At, Sketch};
use super::{BEAT, BESIDE, Pulse, endless, vitals};
use crate::body::REST;
use crate::heart::Heart;

/// How far the trace moves in a second, in units.
const SPEED: f32 = 16.0;
/// Columns left of everything.
pub const MARGIN: i32 = 2;

#[derive(Default)]
pub struct HeadView {
    sketch: Sketch,
    line: Vec<(At, Color)>,
    /// How busy each thread is shown to be: on its way to what it is.
    threads: Vec<f32>,
    last: f64,
}

impl Styled for HeadView {}

impl HeadView {
    /// The trace between two places across, `h` high.
    fn draw(&mut self, app: &Pulse, theme: &Theme, [left, right]: At, h: f32) {
        let now = app.time();
        let head = right - 2.0;
        let (base, tall) = (h * 0.80, h * 0.66);
        let place = |t: f64, high: f32| [head - (now - t) as f32 * SPEED, base - high * tall];
        self.line.clear();
        for beat in app.heart.beats() {
            let color = heat(theme, beat.drive.rate);
            let points =
                Heart::points(beat).map(|(after, high)| (beat.at + f64::from(after), high));
            let points = points.take_while(|(t, _)| *t <= now);
            self.line.extend(points.map(|(t, high)| (place(t, high), color)));
        }
        let color = heat(theme, app.body.rate());
        let end = place(now, app.heart.height(now));
        self.line.push((end, color));
        // what was drawn a while ago goes out, as on a screen of old
        let lit = |x: f32| ((x - left) / (head - left)).clamp(0.0, 1.0).powf(1.2);
        for pair in self.line.windows(2) {
            let ([from, to], color) = ([pair[0].0, pair[1].0], pair[1].1);
            if from[0] >= left {
                self.sketch.stroke(from, to, 0.42, color, lit(to[0]));
            }
        }
        let felt = app.heart.felt(now);
        self.sketch.glow(end, 0.7, 2.5 + 2.0 * felt, color, 0.25 + 0.25 * felt);
        self.sketch.disc(end, 0.8, color, 1.0);
    }

    /// The rate as a sum: rest, and what each program adds. Answers where it ends.
    fn paint_sum(app: &Pulse, canvas: &mut Canvas<'_>, mut x: i32, y: i32, end: i32) -> i32 {
        let theme = canvas.theme();
        let ink = |fg, bold| TextStyle { fg, bg: theme.panel_bg, bold };
        let mut say = |number: String, name: &str, color: Color, room: i32| {
            let fits = x + width::of_text(&number) + width::of_text(name) + 1 + room <= end;
            if fits {
                x += canvas.text(x, y, &number, ink(color, true)) + 1;
                x += canvas.text(x, y, name, ink(theme.dim, false)) + 3;
            }
            fits
        };
        say(format!("{REST:.0}"), "at rest", theme.text, 0);
        let mut told = REST;
        for cause in app.body.causes(8, 0.95) {
            // with room left to say what the others add
            let color = heat(theme, REST + cause.beats * 2.2);
            if !say(format!("+{:.0}", cause.beats), &cause.name, color, 18) {
                break;
            }
            told += cause.beats.round();
        }
        let left = app.body.rate().round() - told;
        if left >= 1.0 {
            say(format!("+{left:.0}"), "all others", theme.text, 0);
        }
        x
    }
}

impl Widget<Pulse> for HeadView {
    type Event = ();

    fn mounted(&mut self, cx: &mut Cx<'_, Pulse, ()>) {
        cx.ui.animate(BEAT, 0.0, 1.0, endless());
    }

    fn animate(&mut self, cx: &mut Cx<'_, Pulse, ()>, _key: u32, _value: f32) {
        let seconds = (cx.app.now - self.last).clamp(0.0, 0.25) as f32;
        cx.app.open_game(&mut cx.ui, seconds);
        let part = 1.0 - (-seconds * 5.0).exp();
        self.last = cx.app.now;
        self.threads.resize(cx.app.body.threads.len(), 0.0);
        for (shown, share) in self.threads.iter_mut().zip(&cx.app.body.threads) {
            *shown += (share - *shown) * part;
        }
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let units = canvas.units();
        let whole = units.of(w, h - 1);
        let rate = app.body.rate();
        self.sketch.begin(canvas);

        let signs = match w {
            BESIDE.. => vitals::WIDE,
            70.. => vitals::NARROW,
            _ => 0,
        };
        if signs > 0 {
            vitals::paint(app, canvas, &mut self.sketch, &self.threads, [signs, h - 1]);
        }
        let high = (whole[1] - units.row * 0.6).min(27.0);
        let left = units.of(MARGIN, 0)[0];
        let figures = self.sketch.figures(
            &format!("{rate:.0}"),
            [left, units.row * 0.3],
            high,
            (high * 0.030).max(0.6),
            heat(theme, rate),
        );
        // the trace begins where three figures end, however many there are now
        let from = left + figures.max(high * 2.1) + 12.0;
        self.draw(app, theme, [from, units.of(w - signs - 3, 0)[0]], whole[1]);
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let sketch = (&self.sketch.points, &self.sketch.marks);
        canvas.drawing(Rect::new(0, 0, w, h - 1), sketch, still, theme.panel_bg);

        let ink = |fg, bold| TextStyle { fg, bg: theme.panel_bg, bold };
        let zone = app.body.zone().name();
        let x = MARGIN + canvas.text(MARGIN, h - 1, zone, ink(heat(theme, rate), true)) + 3;
        let x = Self::paint_sum(app, canvas, x, h - 1, w - MARGIN);
        let (waited, what) = app.body.waiting.worst();
        if waited >= 0.05 {
            let line = format!("uneven: waits for {what} {:.0}% of the time", waited * 100.0);
            if x + width::of_text(&line) + MARGIN <= w {
                canvas.text_right(h - 1, &line, ink(theme.warning, false), MARGIN);
            }
        }
    }
}

/// The memory as one thin line, each program's part of it as long as what it holds.
#[derive(Default)]
pub struct MemoryView {
    sketch: Sketch,
}

impl Styled for MemoryView {}

impl Widget<Pulse> for MemoryView {
    type Event = ();

    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        let mut all = DefaultHasher::new();
        (cx.app.look().to_bits(), &cx.app.chosen).hash(&mut all);
        all.finish()
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let memory = app.body.memory;
        if memory.total == 0 {
            return;
        }
        let w = canvas.width();
        let units = canvas.units();
        let (left, long) = (units.of(MARGIN, 0)[0], units.of(w - 2 * MARGIN, 0)[0]);
        let mut loads: Vec<_> = app.body.loads.iter().filter(|load| load.held.ram > 0).collect();
        loads.sort_by_key(|load| std::cmp::Reverse(load.held.ram));
        let mut rest = memory.used();
        let mut pieces: Vec<(&str, u64, f32)> = Vec::new();
        for load in loads.iter().take_while(|load| load.held.ram * 110 > memory.total) {
            let size = load.held.ram.min(rest);
            rest -= size;
            pieces.push((&load.name, size, 0.9));
        }
        let packed = memory.packed.min(rest);
        pieces.push(("others", rest - packed, 0.55));
        if packed > 0 {
            pieces.push(("packed swap", packed, 0.4));
        }
        pieces.push(("cache", memory.cache(), 0.18));
        pieces.push(("free", memory.free, 0.0));

        self.sketch.begin(canvas);
        let y = units.row * 0.5;
        if !self.sketch.dots() {
            self.sketch.line([left, y], [left + long, y], 0.25, theme.dim, 0.5);
        }
        let mut from = left;
        let mut free = MARGIN;
        for (name, size, light) in pieces {
            let part = size as f32 / memory.total as f32 * long;
            let chosen = app.chosen.as_deref() == Some(name);
            let color = if chosen { theme.accent } else { theme.text };
            if light > 0.0 && part > 1.6 {
                // a piece of dots ends a whole character before the next, which has another colour
                let gap = if self.sketch.dots() { 2.0 } else { 1.0 };
                let to = (from + part - gap).max(from + 0.6);
                self.sketch.line([from + 0.6, y], [to, y], 1.1, color, light.max(0.3));
            }
            if light == 0.0 && self.sketch.dots() {
                // where dots are all there is, the rail would fill the gaps between the pieces
                self.sketch.line([from + 0.6, y], [from + part, y], 0.25, theme.dim, 0.4);
            }
            // the names stand under their beginnings, as far as there is room
            let at = units.cell([from + 0.6, 0.0]).x.max(free);
            let text = format!("{name} {}", bytes(size));
            let columns = width::of_text(&text);
            // not too far from it either
            let off = at - units.cell([from + 0.6, 0.0]).x;
            if at + columns <= w - MARGIN && (off <= 14 || chosen || light < 0.3) {
                let fg = if chosen { theme.accent } else { theme.dim };
                canvas.text(at, 1, &text, TextStyle { fg, bg: theme.panel_bg, bold: false });
                free = at + columns + 2;
            }
            from += part;
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let line = (&self.sketch.points, &self.sketch.marks);
        canvas.drawing(Rect::new(0, 0, w, 1), line, still, theme.panel_bg);
    }
}
