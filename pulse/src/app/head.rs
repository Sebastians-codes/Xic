//! The top of the screen: the rate in large thin figures, the trace of the beats beside it, and
//! under both what the rate is made of. At the right the other vital signs.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{MouseEvent, PointerShape};
use qxtui::{Color, Point, Rect};

use super::glide::{go, part};
use super::ink::{heat, memory};
use super::sketch::{At, Sketch};
use super::{BEAT, BESIDE, Pulse, endless, vitals};
use crate::body::{REST, Zone};
use crate::heart::Heart;
use crate::words::{bytes, when};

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
    /// Where the parts of the sum stand, and how much of each is seen.
    says: HashMap<Arc<str>, (f32, f32)>,
    /// How far figures go in this frame.
    part: f32,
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
        let color = heat(theme, app.seen.rate);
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
    fn paint_sum(
        &mut self,
        app: &Pulse,
        canvas: &mut Canvas<'_>,
        mut x: i32,
        y: i32,
        end: i32,
    ) -> i32 {
        let (theme, ground) = (canvas.theme(), canvas.theme().overlay_ground());
        let glides = canvas.has_shapes();
        let mut before = std::mem::take(&mut self.says);
        let mut say = |number: String, name: Arc<str>, color: Color, room: i32| {
            let wide = width::of_text(&number) + 1;
            if x + wide + width::of_text(&name) + room > end {
                return false;
            }
            let to = x as f32;
            x += wide + width::of_text(&name) + 3;
            // one that changes its place among the others comes up there: letters never cross
            let was = before.remove(&name).filter(|(at, _)| (to - at).abs() < 4.0);
            let (mut at, mut bright) = was.unwrap_or((to, 0.0));
            go(&mut at, to, self.part, 0.02);
            go(&mut bright, 1.0, self.part, 0.01);
            self.says.insert(name.clone(), (at, bright));
            let (at, bright) = if glides { (at, bright) } else { (to, 1.0) };
            let ink = |fg: Color, bold| TextStyle {
                fg: fg.faded(ground, 1.0 - bright),
                bg: theme.panel_bg,
                bold,
            };
            let y = y as f32;
            canvas.free_text([at, y], &number, ink(color, true), Anchor::Start);
            canvas.free_text([at + wide as f32, y], &name, ink(theme.dim, false), Anchor::Start);
            true
        };
        say(format!("{REST:.0}"), "at rest".into(), theme.text, 0);
        let mut told = REST;
        for cause in app.seen.causes(0.95) {
            // with room left to say what the others add
            let color = heat(theme, REST + cause.beats * 2.2);
            if !say(format!("+{:.0}", cause.beats), cause.name, color, 18) {
                break;
            }
            told += cause.beats.round();
        }
        let left = app.seen.rate.round() - told;
        if left >= 1.0 {
            say(format!("+{left:.0}"), "all others".into(), theme.text, 0);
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
        cx.app.turn(&mut cx.ui, seconds);
        cx.app.turn_offer(seconds);
        self.part = part(seconds);
        self.last = cx.app.now;
        self.threads.resize(cx.app.body.threads.len(), 0.0);
        for (shown, share) in self.threads.iter_mut().zip(&cx.app.body.threads) {
            *shown += (share - *shown) * self.part;
        }
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let units = canvas.units();
        let whole = units.of(w, h - 1);
        let rate = app.seen.rate;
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
        let sketch = self.sketch.drawn();
        canvas.drawing(Rect::new(0, 0, w, h - 1), sketch, still, theme.panel_bg);

        let ink = |fg, bold| TextStyle { fg, bg: theme.panel_bg, bold };
        if app.no_past {
            // else the graph and the field say it
            if app.write_time(canvas, [MARGIN, h - 1]).is_some() {
                return;
            }
            if let Some(then) = app.then().filter(|_| app.small) {
                let time = when(app.zone.show(then.at), app.zone.show(app.seen()));
                canvas.text(MARGIN, h - 1, &time, ink(theme.accent, false));
                return;
            }
        }
        let zone = Zone::of(rate).name();
        let x = MARGIN + canvas.text(MARGIN, h - 1, zone, ink(heat(theme, rate), true)) + 3;
        let x = self.paint_sum(app, canvas, x, h - 1, w - MARGIN);
        let (waited, what) = app.body.waiting.worst();
        if waited >= 0.05 {
            let line = format!("uneven: waits for {what} {:.0}% of the time", waited * 100.0);
            if x + width::of_text(&line) + MARGIN <= w {
                canvas.text_right(h - 1, &line, ink(theme.warning, false), MARGIN);
            }
        }
    }
}

/// A piece of the memory: who holds it, how much, and how brightly it is drawn.
type Piece = (Arc<str>, f32, f32);

/// The memory as one thin line, each program's part of it as long as what it holds.
#[derive(Default)]
pub struct MemoryView {
    sketch: Sketch,
    /// The pieces as they are seen, in the order they stand.
    pieces: Vec<Piece>,
    last: f64,
    moving: bool,
    /// The pointer is on what tells of the keys.
    pointed: bool,
}

impl Styled for MemoryView {}

/// Whether that is where one is told of the keys.
fn is_hint(at: Point, w: i32) -> bool {
    at.y == 1 && (w - MARGIN - 6..w - MARGIN).contains(&at.x)
}

impl MemoryView {
    fn pieces(app: &Pulse) -> Vec<Piece> {
        let memory = app.body.memory;
        let mut loads: Vec<_> = app.body.loads.iter().filter(|load| load.held.ram > 0).collect();
        loads.sort_by_key(|load| std::cmp::Reverse(load.held.ram));
        let mut rest = memory.used();
        let mut pieces: Vec<(Arc<str>, u64, f32)> = Vec::new();
        for load in loads.iter().take_while(|load| load.held.ram * 110 > memory.total) {
            let size = load.held.ram.min(rest);
            rest -= size;
            pieces.push((load.name.clone(), size, 0.9));
        }
        let packed = memory.packed.min(rest);
        pieces.push(("others".into(), rest - packed, 0.55));
        if packed > 0 {
            pieces.push(("packed swap".into(), packed, 0.4));
        }
        pieces.push(("cache".into(), memory.cache(), 0.18));
        pieces.push(("free".into(), memory.free, 0.0));
        pieces.into_iter().map(|(name, size, light)| (name, size as f32, light)).collect()
    }
}

impl Widget<Pulse> for MemoryView {
    type Event = ();

    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        let mut all = DefaultHasher::new();
        let now = self.moving.then(|| cx.app.now.to_bits());
        (cx.app.look().to_bits(), now, &cx.app.chosen, self.pointed).hash(&mut all);
        all.finish()
    }

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, ()>, event: &MouseEvent) -> bool {
        let rect = cx.ui.rect();
        self.pointed = is_hint(Point::new(event.x - rect.x, event.y - rect.y), rect.w);
        false
    }

    fn pointer_left(&mut self, _cx: &mut Cx<'_, Pulse, ()>, _to: WidgetId) {
        self.pointed = false;
    }

    fn pointer_shape(&self, _cx: &View<'_, Pulse>, _at: Point) -> Option<PointerShape> {
        self.pointed.then_some(PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, Pulse, ()>, at: Point) {
        if is_hint(at, cx.ui.rect().w) {
            cx.ui.emit(());
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, ()>) {
        let seconds = (cx.app.now - self.last) as f32;
        self.last = cx.app.now;
        let before = std::mem::replace(&mut self.pieces, Self::pieces(cx.app));
        let near = cx.app.body.memory.total as f32 * 1e-4;
        self.moving = false;
        for (name, size, _) in &mut self.pieces {
            // what is new grows out of what the others were
            let was = before.iter().find(|(other, ..)| other == name).map(|(_, was, _)| *was);
            let mut seen = was.unwrap_or(if before.is_empty() { *size } else { 0.0 });
            self.moving |= go(&mut seen, *size, part(seconds), near);
            *size = seen;
        }
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        // on their way they are together as much as there is
        let total: f32 = self.pieces.iter().map(|(_, size, _)| size).sum();
        if total <= 0.0 {
            return;
        }
        let w = canvas.width();
        let units = canvas.units();
        let (left, long) = (units.of(MARGIN, 0)[0], units.of(w - 2 * MARGIN, 0)[0]);

        self.sketch.begin(canvas);
        let y = units.row * 0.5;
        if !self.sketch.dots() {
            self.sketch.line([left, y], [left + long, y], 0.25, theme.dim, 0.5);
        }
        let mut from = left;
        let mut free = MARGIN as f32;
        // where one is told of all the keys
        let [hint, words] = ["?", " keys"];
        let at = w - MARGIN - width::of_text(words) - 1;
        let free_to = at - 3;
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let light = if self.pointed { theme.text } else { theme.dim };
        canvas.text(at, 1, hint, ink(theme.text));
        canvas.text(at + 1, 1, words, ink(light));
        for &(ref name, size, light) in &self.pieces {
            let part = size / total * long;
            let chosen = app.chosen.as_ref() == Some(name);
            let color = if chosen { theme.accent } else { memory(theme) };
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
            let begins = units.cells([from + 0.6, 0.0])[0];
            let begins = if self.sketch.dots() { begins.floor() } else { begins - 0.3 };
            let at = begins.max(free);
            let text = format!("{name} {}", bytes(size as u64));
            let end = at + width::of_text(&text) as f32;
            // not too far from it either
            if end <= free_to as f32 && (at - begins <= 14.0 || chosen || light < 0.3) {
                let fg = if chosen { theme.accent } else { theme.dim };
                let ink = TextStyle { fg, bg: theme.panel_bg, bold: false };
                canvas.free_text([at, 1.0], &text, ink, Anchor::Start);
                free = end + 2.0;
            }
            from += part;
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let line = self.sketch.drawn();
        canvas.drawing(Rect::new(0, 0, w, 1), line, still, theme.panel_bg);
    }
}
