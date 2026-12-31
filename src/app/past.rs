//! The rate over the last minutes, as a watch shows a run: how hard it was, when, and why.

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Styled, View, Widget};
use qxtui::render::drawing::Camera;
use qxtui::render::width;
use qxtui::render::{Anchor, TextStyle};
use qxtui::terminal::{MouseEvent, MouseKind};
use qxtui::{Point, Rect};

use super::Pulse;
use super::head::MARGIN;
use super::ink::{ago, heat};
use super::sketch::{Sketch, Words};
use crate::body::{MOST, Moment, REST, Zone};

/// How many seconds the curve may show.
const SPANS: [f32; 5] = [30.0, 60.0, 150.0, 300.0, 600.0];
/// Columns for the names of the zones.
const NAMES: i32 = 9;

pub struct PastView {
    curve: Sketch,
    /// Which of [`SPANS`].
    span: usize,
    /// Where the pointer is, in units from the left.
    pointed: Option<f32>,
    /// How many units a second it moves.
    pace: f32,
}

impl Default for PastView {
    fn default() -> Self {
        Self { curve: Sketch::default(), span: 3, pointed: None, pace: 0.0 }
    }
}

impl Styled for PastView {}

/// Where things are in the view, in units.
#[derive(Clone, Copy)]
struct Place {
    left: f32,
    right: f32,
    height: f32,
    /// Units a second.
    pace: f32,
    now: f32,
}

impl Place {
    fn x(&self, moment: &Moment) -> f32 {
        self.right - (self.now - moment.at.as_secs_f32()) * self.pace
    }

    fn y(&self, rate: f32) -> f32 {
        let (top, foot) = (1.5, self.height - 0.8);
        foot - (rate - REST) / (MOST - REST) * (foot - top)
    }
}

impl PastView {
    pub fn span(&self) -> f32 {
        SPANS[self.span]
    }

    fn place(&self, app: &Pulse, [w, h]: [f32; 2]) -> Place {
        let left = NAMES as f32 * 2.0;
        let right = w - MARGIN as f32 * 2.0;
        Place { left, right, height: h, pace: (right - left) / self.span(), now: app.seen() }
    }

    /// The moment nearest to the pointer.
    fn moment<'a>(&self, app: &'a Pulse, place: Place) -> Option<&'a Moment> {
        let at = self.pointed.filter(|&x| x >= place.left)?;
        let off = |moment: &&Moment| (place.x(moment) - at).abs();
        app.body.history.iter().min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    fn draw(&mut self, app: &Pulse, canvas: &Canvas<'_>, place: Place) {
        let theme = canvas.theme();
        let curve = &mut self.curve;
        let dots = curve.dots();
        for zone in Zone::ALL {
            let y = place.y(zone.from());
            let light = if dots { 0.45 } else { 0.28 };
            // it ends before the words, and goes on behind them
            let words = curve.words().filter(|[from, to]| (from[1]..to[1]).contains(&y));
            let [from, to] = words.map_or([place.right; 2], |[from, to]| [from[0], to[0]]);
            for [from, to] in [[place.left, from], [to, place.right]] {
                if to - from > 1.0 {
                    curve.line([from, y], [to, y], 0.2, theme.dim, light);
                }
            }
        }
        let mut last: Option<[f32; 2]> = None;
        let foot = place.y(REST);
        for moment in &app.body.history {
            let x = place.x(moment);
            let to = [x, place.y(moment.rate)];
            if let Some(from) = last.replace(to)
                && x >= place.left
            {
                let from = if from[0] < place.left {
                    let part = (place.left - from[0]) / (to[0] - from[0]);
                    [place.left, from[1] + (to[1] - from[1]) * part]
                } else {
                    from
                };
                let color = heat(theme, moment.rate);
                // what lies under the curve, densest close to it
                let columns = ((to[0] - from[0]) / 0.8).ceil().max(1.0) as i32;
                let wide = (to[0] - from[0]) / columns as f32;
                for column in 0..columns {
                    let part = (column as f32 + 0.5) / columns as f32;
                    let top = from[1] + (to[1] - from[1]) * part;
                    let x = from[0] + (to[0] - from[0]) * part;
                    for (depth, alpha) in [(1.0, 0.04), (0.6, 0.04), (0.3, 0.06)] {
                        let end = top + (foot - top) * depth;
                        let alpha = alpha * curve.open([x, top]);
                        curve.line([x, top], [x, end], wide.max(0.13), color, alpha);
                    }
                }
                let light = 0.95 * curve.open([to[0], to[1]]);
                curve.stroke(from, to, 0.5, color, light);
            }
        }
        if let Some(moment) = self.moment(app, place) {
            let color = heat(theme, moment.rate);
            let [x, y] = [place.x(moment), place.y(moment.rate)];
            self.curve.line([x, 0.5], [x, foot], 0.3, theme.text, 0.35);
            self.curve.glow([x, y], 0.8, 4.0, color, 0.35);
            self.curve.disc([x, y], 0.9, color, 1.0);
        }
    }

    /// The highest points say what made them.
    fn paint_peaks(&self, app: &Pulse, canvas: &mut Canvas<'_>, place: Place) {
        let theme = canvas.theme();
        let units = canvas.units();
        let history = &app.body.history;
        let words = self.curve.words().map(|[from, to]| {
            let ([left, top], [right, foot]) = (units.cells(from), units.cells(to));
            Rect::new(left as i32, top as i32, (right - left) as i32 + 2, (foot - top) as i32)
        });
        let mut taken: Vec<Rect> = words.into_iter().collect();
        let mut tops: Vec<usize> = (0..history.len())
            .filter(|&at| {
                let rate = history[at].rate;
                // the highest for a while around it, and no peak that is still growing
                let near = at.saturating_sub(12)..(at + 13).min(history.len());
                rate >= Zone::Easy.from() + 8.0
                    && at + 2 < history.len()
                    && near.into_iter().all(|other| history[other].rate <= rate)
            })
            .collect();
        tops.sort_by(|&a, &b| history[b].rate.total_cmp(&history[a].rate));
        for at in tops {
            let moment = &history[at];
            let Some(cause) = moment.causes.first() else { continue };
            let text = format!("{} +{:.0}", cause.name, cause.beats);
            let columns = width::of_text(&text);
            let [x, y] = units.cells([place.x(moment), place.y(moment.rate)]);
            let edge = columns as f32 / 2.0;
            let x = x.min((canvas.width() - MARGIN) as f32 - edge);
            let y = (y - 1.35).max(0.0);
            let area = Rect::new((x - edge) as i32 - 1, y as i32, columns + 3, 2);
            let free = taken.iter().all(|other| other.intersect(area).is_empty());
            if !free || area.x < NAMES {
                continue;
            }
            taken.push(area);
            let style = TextStyle {
                fg: heat(theme, REST + cause.beats * 2.2),
                bg: theme.panel_bg,
                bold: false,
            };
            canvas.free_text([x, y], &text, style, Anchor::Middle);
        }
    }

    /// What it was like at the moment the pointer is on, in one line: the rate, what raised it,
    /// and how long ago that is.
    fn words(app: &Pulse, theme: &Theme, moment: &Moment, now: f32, room: i32) -> Words {
        let when = ago(now - moment.at.as_secs_f32());
        let mut words = Words::default();
        words.say(format!("{:.0} ", moment.rate), heat(theme, moment.rate), true);
        words.say(format!("{}   ", Zone::of(moment.rate).name()), theme.text, false);
        for cause in &moment.causes {
            let beats = format!("+{:.0} ", cause.beats);
            let name = format!("{}   ", cause.name);
            let wide = [&beats, &name, &when].map(|text| width::of_text(text));
            if words.wide() + wide.iter().sum::<i32>() > room {
                break;
            }
            let chosen = app.chosen.as_ref() == Some(&cause.name);
            words.say(beats, heat(theme, REST + cause.beats * 2.2), true);
            words.say(name, if chosen { theme.accent } else { theme.text }, false);
        }
        words.say(when, theme.dim, false);
        words
    }
}

impl Widget<Pulse> for PastView {
    type Event = ();

    /// It creeps: painting it for each frame would show the same picture many times.
    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        cx.app.steps(self.pace)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, ()>, event: &MouseEvent) -> bool {
        match event.kind {
            MouseKind::Motion | MouseKind::Press => {
                self.pointed = Some(cx.ui.units_at(event)[0]);
                cx.ui.repaint();
                false
            }
            MouseKind::WheelUp => {
                self.span = self.span.saturating_sub(1);
                cx.ui.repaint();
                true
            }
            MouseKind::WheelDown => {
                self.span = (self.span + 1).min(SPANS.len() - 1);
                cx.ui.repaint();
                true
            }
            _ => false,
        }
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Pulse, ()>, _to: qxtui::core::WidgetId) {
        self.pointed = None;
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let units = canvas.units();
        // an empty row under it
        let place = self.place(app, units.of(w, h - 1));
        self.pace = place.pace;
        self.curve.begin(canvas);
        let words = self.moment(app, place).map(|moment| {
            // beside the line that marks the moment, on the side with more room
            let x = units.cells([place.x(moment), 0.0])[0];
            let [before, after] = [x - 2.0 - NAMES as f32, (w - MARGIN) as f32 - x - 2.0];
            let room = before.max(after) as i32;
            let words = Self::words(app, theme, moment, place.now, room);
            let x = if after >= before { x + 2.0 } else { x - 2.0 - words.wide() as f32 };
            (words, [x.max(0.0), 0.0])
        });
        if let Some((words, at)) = &words {
            self.curve.leave(words.room(*at, units));
        }
        self.draw(app, canvas, place);
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let curve = (&self.curve.points, &self.curve.marks);
        canvas.drawing(Rect::new(0, 0, w, h), curve, still, theme.panel_bg);

        let mut above = f32::INFINITY;
        for zone in Zone::ALL {
            let y = units.cells([0.0, place.y(zone.from())])[1] - 1.0;
            // each name stands on the line where its zone begins, if there is room
            if y < 0.0 || above - y < 1.0 {
                continue;
            }
            above = y;
            let on = app.body.zone() == zone;
            let fg = if on { heat(theme, app.body.rate()) } else { theme.dim };
            let style = TextStyle { fg, bg: theme.panel_bg, bold: on };
            canvas.free_text([0.5, y], zone.name(), style, Anchor::Start);
        }
        self.paint_peaks(app, canvas, place);
        if let Some((words, at)) = words {
            words.paint(canvas, at);
        }
    }

    fn hover_item(&self, _cx: &View<'_, Pulse>, x: i32, _y: i32) -> Option<u64> {
        Some(Point::new(x, 0).x as u64)
    }
}
