//! The whole day in a strip below the graph: which piece of it that shows, when something
//! happened and when games were played. A press goes to a moment, and the ends of the piece can be
//! drawn apart.

use std::sync::PoisonError;

use qxtui::Rect;
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::{Camera, Units};
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point};

use super::Pulse;
use super::across::Across;
use super::curve::{self, Ink};
use super::head::MARGIN;
use super::ink::{heat, warmth};
use super::past::NAMES;
use super::sketch::{At, Sketch, inside};
use crate::away::What;
use crate::body::{MOST, REST};
use crate::words::long;

/// Rows it has: two are the curve's, and below them are its hours.
pub const ROWS: i32 = 3;
/// What those may be apart, in seconds.
const HOURS: [i64; 8] = [300, 600, 1800, 3600, 7200, 10_800, 21_600, 43_200];
/// Units across from one value to the next, and the seconds that are at least between them.
const FINE: f32 = 1.2;
const SHORT: f64 = 8.0;
/// How near an end of the piece is taken by it, and how wide that has to be for it, in units.
const GRIP: f32 = 2.0;
const WIDE: f32 = 14.0;
/// How wide the piece is at least, so that it is seen.
const LEAST: f32 = 6.0;
/// How far the light it lies in takes to go out at both ends.
const SOFT: f32 = 3.0;
/// How near what happened is pointed at, and how much of it is seen however short it was.
const NEAR: f32 = 1.6;
const SHOWN: f32 = 2.0;

#[derive(Clone, Debug, PartialEq)]
pub enum StripEvent {
    /// The moment under the pointer; the last one as it is let go.
    Go {
        at: f64,
        held: bool,
    },
    /// The graph is to show what lies between two times.
    Stretch([f64; 2]),
    /// And so many times as much.
    Zoom(f64),
    Slide(f64),
}

/// What the pointer holds.
#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Moment,
    /// An end of the piece: the time at the other one.
    End(f64),
}

/// The day as it is drawn, worked out again only as more is recorded.
#[derive(Default)]
struct Known {
    key: (usize, u64, i32),
    from: f64,
    every: f64,
    values: Vec<Option<f32>>,
    games: Vec<[f64; 2]>,
}

#[derive(Default)]
pub struct StripView {
    sketch: Sketch,
    pixel: f32,
    /// The seconds in half a pixel.
    step: f64,
    known: Known,
    /// Where the pointer is, in units from the left, and what it holds.
    pointed: Option<f32>,
    grip: Option<Grip>,
}

impl Styled for StripView {}

/// The day as it stands in a strip so wide, in units.
pub fn across(app: &Pulse, wide: f32) -> Across {
    let [first, now] = app.known();
    // there is always some of it, also as pulse has only just begun
    let times = [first.min(now - 60.0), now];
    let left = NAMES as f32 * 2.0;
    // one that has no room is still none the wrong way round
    let places = [left, (wide - MARGIN as f32 * 2.0).max(left + 1.0)];
    let record = app.record.read().unwrap_or_else(PoisonError::into_inner);
    let moments = record.moments();
    let holes = moments.windows(2).map(|pair| [pair[0].at, pair[1].at]);
    Across::new(places, times, holes.chain(moments.last().map(|last| [last.at, now])))
}

impl Known {
    fn follow(&mut self, app: &Pulse, across: &Across) {
        let record = app.record.read().unwrap_or_else(PoisonError::into_inner);
        let moments = record.moments();
        let last = moments.last().map_or(0.0, |last| last.at);
        let [left, right] = across.ends();
        let key = (moments.len(), last.to_bits(), (right - left) as i32);
        if key == self.key {
            return;
        }
        self.key = key;
        let [from, to] = [across.at(left), across.at(right)];
        // by steps of the clock, so that it does not shimmer as time goes on
        self.every = (f64::from(FINE) / across.pace()).log2().ceil().exp2().max(SHORT);
        self.from = (from / self.every).floor() * self.every;
        let count = ((to - self.from) / self.every) as usize + 1;
        let values = moments.iter().map(|moment| (moment.at, moment.rate));
        self.values = curve::tops(values, self.from, self.every, count);
        self.games.clear();
        for moment in moments.iter().filter(|moment| !moment.games.is_empty()) {
            match self.games.last_mut() {
                Some([_, to]) if moment.at - *to < 120.0 => *to = moment.at,
                _ => self.games.push([moment.at; 2]),
            }
        }
    }
}

/// How bad that was, as warm as it is drawn. Nothing for what is no trouble.
fn bad(what: What) -> Option<f32> {
    Some(match what {
        What::Hot(_) | What::Full(_) => 1.0,
        What::Stuck => 0.8,
        What::Stuttered(_) => 0.6,
        What::Grew(_) => 0.45,
        What::Busy(_) | What::Drained(..) | What::Off => return None,
    })
}

impl StripView {
    /// The ends of the piece that the graph shows, never so near that it is none.
    fn piece(app: &Pulse, across: &Across) -> At {
        let [left, right] = across.ends();
        let [from, to] = app.sight.map(|at| across.x(at).clamp(left, right));
        let narrow = (LEAST - (to - from)).max(0.0);
        let from = (from - narrow / 2.0).max(left);
        [from, (to + narrow / 2.0).max(from + LEAST).min(right)]
    }

    /// Where the light it lies in is full. It goes out around the ends of the piece, but never
    /// beyond those of the day: there is nothing there to be seen.
    fn full([from, to]: At, [left, right]: At) -> At {
        let (from, to) =
            ((from + SOFT / 2.0).max(left + SOFT), (to - SOFT / 2.0).min(right - SOFT));
        if from <= to { [from, to] } else { [(from + to) / 2.0; 2] }
    }

    /// The end of it that is taken at a place, and the other one.
    fn grip(app: &Pulse, across: &Across, x: f32) -> Option<(f32, f64)> {
        let [from, to] = Self::piece(app, across);
        if to - from < WIDE {
            return None;
        }
        let near = |end: f32| (end - x).abs() <= GRIP;
        // the one that is now stays there
        let right = near(to) && to < across.ends()[1] - 0.5;
        near(from).then_some((from, app.sight[1])).or(right.then_some((to, app.sight[0])))
    }

    /// What is under the pointer: a time, or when something happened beside it.
    fn over(app: &Pulse, across: &Across, x: f32) -> Option<f64> {
        let [left, right] = across.ends();
        if x < left - 1.0 || x > right + 1.0 {
            return None;
        }
        let events = app.pages.events.iter().flatten().filter(|event| bad(event.what).is_some());
        let near = events.map(|event| (event.peak, (across.x(event.peak) - x).abs()));
        let near = near.filter(|(_, off)| *off <= NEAR).min_by(|a, b| a.1.total_cmp(&b.1));
        Some(near.map_or_else(|| across.at(x), |(peak, _)| peak))
    }
}

impl Widget<Pulse> for StripView {
    type Event = StripEvent;

    fn flags(&self) -> Flags {
        Flags { captures_mouse: true, ..Flags::default() }
    }

    /// It stands all but still: only the piece that is shown moves.
    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let app = cx.app;
        let mut all = DefaultHasher::new();
        // by halves of a pixel, which is some seconds
        let steps = |at: f64| (at / self.step.max(0.05)) as i64;
        (app.sight.map(steps), app.then().map(|then| steps(then.at))).hash(&mut all);
        (app.pages.events.as_ref().map(Vec::len), steps(app.now)).hash(&mut all);
        all.finish()
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, StripEvent>) {
        self.pixel = 2.0 / cx.ui.cell_pixels().w.max(1) as f32;
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, StripEvent>, event: &MouseEvent) -> bool {
        let x = cx.ui.units_at(event)[0];
        let rect = cx.ui.rect();
        let across = &across(cx.app, Units::of(cx.ui.units(), rect.w, rect.h)[0]);
        cx.ui.repaint();
        self.pointed = Some(x);
        cx.app.over = Self::over(cx.app, across, x);
        let by = match event.kind {
            MouseKind::WheelUp | MouseKind::WheelLeft => -1.0,
            MouseKind::WheelDown | MouseKind::WheelRight => 1.0,
            _ => 0.0,
        };
        let sideways = matches!(event.kind, MouseKind::WheelLeft | MouseKind::WheelRight);
        if by != 0.0 {
            let slides = sideways || event.shift;
            cx.ui.emit(if slides { StripEvent::Slide(by) } else { StripEvent::Zoom(by) });
            return true;
        }
        let pressed = event.kind == MouseKind::Press && event.button == 0;
        if pressed && x >= across.ends()[0] - 2.0 {
            let end = Self::grip(cx.app, across, x);
            self.grip = Some(end.map_or(Grip::Moment, |(_, other)| Grip::End(other)));
        }
        let Some(grip) = self.grip else { return false };
        // a release may have been lost on its way
        let held = event.kind != MouseKind::Release && event.button == 0;
        match grip {
            Grip::Moment => {
                let at = cx.app.over.filter(|_| pressed).unwrap_or_else(|| across.at(x));
                cx.ui.emit(StripEvent::Go { at, held });
            }
            Grip::End(other) => {
                let at = across.at(x);
                cx.ui.emit(StripEvent::Stretch([at.min(other), at.max(other)]));
            }
        }
        if !held {
            self.grip = None;
        }
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Pulse, StripEvent>, _to: WidgetId) {
        self.pointed = None;
        cx.app.over = None;
        cx.ui.repaint();
    }

    fn pointer_shape(&self, cx: &View<'_, Pulse>, _at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let wide = rect.w as f32 * 2.0;
        let x = self.pointed?;
        Self::grip(cx.app, &across(cx.app, wide), x).map(|_| PointerShape::ResizeAcross)
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let units = canvas.units();
        let across = &across(app, units.of(w, h)[0]);
        let [_, right] = across.ends();
        self.step = f64::from(self.pixel) / across.pace() / 2.0;
        self.known.follow(app, across);
        self.sketch.begin(canvas);
        let sketch = &mut self.sketch;
        // above the hours, and where there is room a little away from the graph
        let rows = (h - 1).max(1) as f32;
        let sky = if h > ROWS { units.row * 0.5 } else { 0.0 };
        let (top, foot) = (sky + units.row * 0.3, units.row * (rows - 0.2));
        let dots = sketch.dots();

        let [from, to] = Self::piece(app, across);
        let full = Self::full([from, to], across.ends());
        // the piece that the graph shows lies in light, and what has none fills its cells
        if dots {
            let [from, to] = [(from / 2.0).floor() as i32, (to / 2.0).ceil() as i32];
            let ground = theme.overlay_ground().mix(theme.accent, 0.3);
            canvas.fill_rect(Rect::new(from, h - 3, to - from, 2), ground);
        } else {
            let [from, to] = full;
            // much of it is fainter: a little is to be found, and a lot not to lie over all
            let alpha = 0.38 - 0.16 * ((to - from) / 80.0).min(1.0);
            sketch.pool([[from, sky], [to, foot]], SOFT, (theme.accent, alpha), self.pixel);
        }
        let rail = if dots { 0.45 } else { 0.28 };
        for piece in across.pieces().iter().filter(|piece| !piece.folded) {
            let [from, to] = piece.places.map(|x| [x, foot]);
            sketch.line(from, to, 0.2, theme.dim, rail);
        }

        // what the graph shows is bright, and the rest of the day steps back
        let light = |x: f32| 0.5 + 0.5 * inside(full, SOFT, x);
        let known = &self.known;
        // each value is that of the time around it, and the first may begin before the strip
        let place = |nth: usize| across.x(known.from + (nth as f64 + 0.5) * known.every);
        let high = |rate: f32| (rate - REST) / (MOST - REST);
        let values = known.values.iter().enumerate();
        let points: Vec<_> = values
            .map(|(nth, rate)| (place(nth).min(right), rate.map(high)))
            .filter(|(x, _)| *x >= across.ends()[0])
            .collect();
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            let area = [[first.0, top], [last.0, foot]];
            let color = |high: f32| heat(theme, REST + high * (MOST - REST));
            let ink = Ink { color: &color, light: &light, fills: true, pixel: self.pixel };
            curve::draw(sketch, area, &points, &ink);
        }
        // the foot is bright while a game was played, and warm while something was wrong
        for game in &known.games {
            let [from, to] = game.map(|at| across.x(at));
            sketch.line([from, foot], [to.max(from + SHOWN), foot], 0.4, theme.text, 0.6);
        }
        for event in app.pages.events.iter().flatten() {
            let Some(bad) = bad(event.what) else { continue };
            let [from, x, to] = [event.from, event.peak, event.to].map(|at| across.x(at));
            if x < across.ends()[0] {
                continue;
            }
            let (color, lit) = (warmth(theme, bad), app.over == Some(event.peak));
            let wide = if lit { 0.9 } else { 0.55 };
            sketch.line([from, foot], [to.max(from + SHOWN), foot], wide, color, 0.95);
        }
        let edge = |sketch: &mut Sketch, x: f32, color: Color, alpha: f32| {
            sketch.line([x, sky + 0.15], [x, foot], 0.3, color, alpha);
        };
        let taken = self.pointed.and_then(|x| Self::grip(app, across, x)).map(|(end, _)| end);
        if let Some(end) = taken {
            edge(sketch, end, theme.text, 1.0);
        }
        if let Some(then) = app.then() {
            edge(sketch, across.x(then.at), theme.accent, 1.0);
        }
        if let Some(at) = app.over.filter(|_| self.grip.is_none() && taken.is_none()) {
            edge(sketch, across.x(at), theme.text, 0.4);
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, h), sketch.drawn(), still, theme.panel_bg);

        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        canvas.free_text([0.5, rows - 1.1], "the day", ink(theme.dim), Anchor::Start);
        // where it is folded it says why
        let mut taken = Vec::new();
        for piece in across.pieces().iter().filter(|piece| piece.folded) {
            let [from, to] = piece.places.map(|x| x / 2.0);
            let minutes = ((piece.times[1] - piece.times[0]) / 60.0).round() as usize;
            let text = format!("off {}", long(minutes));
            canvas.free_text(
                [(from + to) / 2.0, rows - 0.7],
                &text,
                ink(theme.dim),
                Anchor::Middle,
            );
            taken.push([from, to]);
        }
        let far = |every: &&i64| **every as f64 * across.pace() / 2.0 >= 9.0;
        let Some(&every) = HOURS.iter().find(far) else { return };
        let [first, now] = [across.at(0.0), across.at(f32::MAX)];
        let ahead = app.zone.local(now) - now;
        let mut at = ((first + ahead) / every as f64).ceil() as i64 * every;
        while at as f64 <= now + ahead {
            let shown = app.zone.show(at as f64 - ahead);
            let text = format!("{:02}:{:02}", shown.hour, shown.minute);
            let x = across.x(at as f64 - ahead) / 2.0;
            let half = width::of_text(&text) as f32 / 2.0;
            let [from, to] = [x - half, x + half];
            let free = taken.iter().all(|[begin, end]| x < *begin || x > *end);
            if free && from >= NAMES as f32 && to <= (w - MARGIN) as f32 {
                canvas.free_text([x, h as f32 - 1.0], &text, ink(theme.dim), Anchor::Middle);
            }
            at += every;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_on_a_piece_ends_where_the_day_does() {
        let day = [20.0, 200.0];
        for piece in [[20.0, 200.0], [20.0, 26.0], [194.0, 200.0], [100.0, 106.0], [60.0, 150.0]] {
            let full = StripView::full(piece, day);
            assert!(piece[0] < full[0] && full[0] <= full[1] && full[1] < piece[1], "{full:?}");
            assert_eq!(inside(full, SOFT, day[0]) + inside(full, SOFT, day[1]), 0.0, "{piece:?}");
            // and half of it is left at an end that is none of the day's
            if piece[1] < day[1] && piece[0] > day[0] {
                assert!((inside(full, SOFT, piece[1]) - 0.5).abs() < 1e-4);
            }
        }
    }
}
