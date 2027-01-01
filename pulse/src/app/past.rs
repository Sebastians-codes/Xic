//! The rate over the last minutes or hours, as a watch shows a run: how hard it was, when, and
//! why.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, PoisonError};

use qxtui::Rect;
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::{Camera, Units};
use qxtui::render::width;
use qxtui::render::{Anchor, TextStyle};
use qxtui::terminal::{MouseEvent, MouseKind};

use super::head::MARGIN;
use super::ink::{ago, clock, heat, warmth, when};
use super::play::{OPENS, shortened};
use super::sight::Sight;
use super::sketch::{At, Sketch, Words, grain};
use super::then::Rather;
use super::{Pulse, Took};
use crate::body::{MOST, Moment, REST, Zone, worst};
use crate::record::{GAP, Record};

/// How much more one sees at each step of the wheel, and how far along time one slides, as a
/// part of what is seen.
const STEP: f64 = 1.4;
const SLIDE: f64 = 0.12;
/// What the times under it may be apart, in seconds.
const TIMES: [i64; 13] = [10, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10_800, 21_600, 43_200];
/// Columns for the names of the zones.
const NAMES: i32 = 9;
/// Units across from one point of the curve to the next, at least.
const FINE: f32 = 0.8;
/// And along the curve from one bend to the next, for fine lines and for dots.
const BEND: [f32; 2] = [0.5, 1.4];
/// How wide half of a stutter's peak is, in units.
const PEAK: f32 = 1.5;
/// The light under the curve: how dense it is so far down to the foot, where nothing is left.
const FILL: [(f32, f32); 5] = [(0.0, 0.30), (0.12, 0.20), (0.35, 0.11), (0.65, 0.045), (1.0, 0.0)];
/// And over it, up to the highest of the moments that one point stands for.
const HAZE: [f32; 2] = [0.24, 0.07];

pub struct PastView {
    curve: Sketch,
    points: Vec<Point>,
    sight: Sight,
    /// When it was last painted.
    last: f64,
    /// Where the pointer is, in units from the left.
    pointed: Option<f32>,
    /// How many units a second it moves.
    pace: f32,
    /// How large a pixel is, in units.
    pixel: f32,
    /// The moment that is shown hangs on the pointer.
    held: bool,
    /// The games that have a line below the curve, and how many of those lines are open.
    games: Vec<Arc<str>>,
    lanes: f32,
}

impl Default for PastView {
    fn default() -> Self {
        Self {
            curve: Sketch::default(),
            points: Vec::new(),
            sight: Sight::default(),
            pointed: None,
            pace: 0.0,
            pixel: FINE,
            last: 0.0,
            held: false,
            games: Vec::new(),
            lanes: 1.0,
        }
    }
}

impl Styled for PastView {}

/// A place on the curve. It stands for one moment, or for all those that lie so close together
/// that one could not tell them apart.
#[derive(Clone, Debug)]
struct Point {
    at: f64,
    rate: f32,
    /// The highest of them, and what made it so.
    top: Moment,
    /// The games that were played in them, each with its longest stutter.
    games: Vec<(Arc<str>, f32)>,
    /// Nobody recorded what was right before it.
    alone: bool,
}

/// Where things are in the view, in units.
#[derive(Clone, Copy)]
struct Place {
    left: f32,
    right: f32,
    height: f32,
    /// Units a second.
    pace: f32,
    /// The time at the right end.
    now: f64,
}

impl Place {
    /// The time at a place across.
    fn at(&self, x: f32) -> f64 {
        self.now - f64::from((self.right - x.max(self.left).min(self.right)) / self.pace)
    }

    fn x(&self, at: f64) -> f32 {
        self.right - ((self.now - at) * f64::from(self.pace)) as f32
    }

    /// The time at the left end.
    fn from(&self) -> f64 {
        self.at(self.left)
    }

    fn y(&self, rate: f32) -> f32 {
        // over the highest there is room for its name
        let (top, foot) = (self.height * 0.17, self.height - 0.8);
        foot - (rate - REST) / (MOST - REST) * (foot - top)
    }

    /// The rate that is so high.
    fn rate(&self, y: f32) -> f32 {
        let [foot, top] = [REST, MOST].map(|rate| self.y(rate));
        REST + (foot - y) / (foot - top) * (MOST - REST)
    }
}

/// The moments since `from`: those we saw ourselves are finer than the record's.
fn moments<'a>(
    record: &'a Record,
    seen: &'a VecDeque<Moment>,
    from: f64,
) -> impl Iterator<Item = &'a Moment> {
    let ours = seen.front().map_or(f64::INFINITY, |first| first.at);
    let kept = record.moments()[record.index(from)..].iter();
    kept.take_while(move |moment| moment.at < ours)
        .chain(seen.iter().skip_while(move |moment| moment.at < from))
}

/// How bad a stutter of so many seconds is, from what one just notices to what takes one out of
/// the game: 0.3 to 1.
fn bad(wait: f32) -> f32 {
    ((wait / 0.025).log2() / 3.0).clamp(0.3, 1.0)
}

/// Those up to a time and the first one after it: the curve goes on to there.
fn up_to<'a>(
    moments: impl Iterator<Item = &'a Moment>,
    until: f64,
) -> impl Iterator<Item = &'a Moment> {
    let mut beyond = false;
    moments.take_while(move |moment| !std::mem::replace(&mut beyond, moment.at > until))
}

/// Puts together what is less than `every` seconds apart. Which ones those are does not depend on
/// where the curve has moved to: it must not shimmer.
fn gather<'a>(points: &mut Vec<Point>, moments: impl Iterator<Item = &'a Moment>, every: f64) {
    points.clear();
    let mut last: Option<(i64, f64, u32)> = None;
    for moment in moments {
        let part = (moment.at / every.max(0.001)).floor() as i64;
        let alone = last.is_some_and(|(_, at, _)| moment.at - at > GAP.max(every * 1.5));
        match (last, points.last_mut()) {
            (Some((of, _, many)), Some(point)) if of == part && !alone => {
                point.rate += (moment.rate - point.rate) / (many + 1) as f32;
                point.at = moment.at;
                for (name, wait) in &moment.games {
                    worst(&mut point.games, name, *wait);
                }
                if moment.rate > point.top.rate {
                    point.top = moment.clone();
                }
                last = Some((part, moment.at, many + 1));
            }
            _ => {
                let (top, games) = (moment.clone(), moment.games.clone());
                points.push(Point { at: moment.at, rate: moment.rate, top, games, alone });
                last = Some((part, moment.at, 1));
            }
        }
    }
}

/// How steep the curve is at each point, so that it goes through all of them without a corner and
/// never higher or lower than they are: between two that were measured it tells nothing new.
fn slopes(line: &[At], alone: impl Fn(usize) -> bool) -> Vec<f32> {
    let steep = |at: usize| {
        let ([x, y], [to_x, to_y]) = (line[at], line[at + 1]);
        (to_y - y) / (to_x - x).max(1e-3)
    };
    (0..line.len())
        .map(|at| {
            if at == 0 || at + 1 == line.len() || alone(at) || alone(at + 1) {
                return 0.0;
            }
            let (before, after) = (steep(at - 1), steep(at));
            if before * after <= 0.0 {
                return 0.0;
            }
            let [from, to] = [line[at][0] - line[at - 1][0], line[at + 1][0] - line[at][0]];
            let (a, b) = (2.0 * to + from, to + 2.0 * from);
            (a + b) / (a / before + b / after)
        })
        .collect()
}

/// How high a curve is part of the way from one height to another, `wide` further, as steep at
/// each end as `slopes` says.
fn bend(t: f32, wide: f32, [from, to]: [f32; 2], slopes: [f32; 2]) -> f32 {
    let (t2, t3) = (t * t, t * t * t);
    let left = from * (2.0 * t3 - 3.0 * t2 + 1.0) + slopes[0] * wide * (t3 - 2.0 * t2 + t);
    left + to * (3.0 * t2 - 2.0 * t3) + slopes[1] * wide * (t3 - t2)
}

impl PastView {
    pub fn sight(&mut self) -> &mut Sight {
        &mut self.sight
    }

    pub fn span(&self) -> f64 {
        self.sight.span()
    }

    fn place(&self, app: &Pulse, [w, h]: At) -> Place {
        let left = NAMES as f32 * 2.0;
        let right = w - MARGIN as f32 * 2.0;
        Place {
            left,
            right,
            height: h,
            pace: (right - left) / self.span() as f32,
            now: self.sight.end(app.seen()),
        }
    }

    /// How far beyond an end the pointer draws the time, in parts of what is seen a second.
    fn beyond(&self, w: i32) -> Option<f64> {
        let (left, right) = (NAMES as f32 * 2.0, (w - MARGIN) as f32 * 2.0);
        let x = self.pointed.filter(|_| self.held)?;
        let off = if x < left { x - left } else { (x - right).max(0.0) };
        // on the right of now there is nothing
        let by = f64::from((off / 12.0).clamp(-1.0, 1.0)) * 0.7;
        (by < 0.0 || by > 0.0 && self.sight.is_away()).then_some(by)
    }

    /// The moment under the pointer is shown on the whole screen.
    fn drag(&mut self, cx: &mut Cx<'_, Pulse, ()>, at: f64) {
        let took = cx.app.go_to(at, Rather::Nearest);
        self.held &= took != Took::Nothing;
        cx.app.hold(self.held);
        if took == Took::Nothing {
            let text = "There is no past yet: pulse has only just begun to record it";
            cx.ui.toast(text.to_owned());
        }
    }

    /// The point nearest to the pointer.
    fn found(&self, app: &Pulse, place: Place) -> Option<&Point> {
        let at = self.pointed.filter(|&x| x >= place.left && !self.held)?;
        // on the moment that is shown there is nothing more to say: all of the screen does
        if app.then().is_some_and(|then| (place.x(then.at) - at).abs() < 4.0) {
            return None;
        }
        let off = |point: &&Point| (place.x(point.at) - at).abs();
        self.points.iter().min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    fn draw(&mut self, app: &Pulse, canvas: &Canvas<'_>, place: Place) {
        let theme = canvas.theme();
        // a height has one colour, whenever that was: nothing changes colour as it moves on
        let color = |y: f32| heat(theme, place.rate(y));
        let then = app.then().map(|then| place.x(then.at));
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
        let foot = place.y(REST);
        let line: Vec<At> = self.points.iter().map(|p| [place.x(p.at), place.y(p.rate)]).collect();
        let alone = |at: usize| self.points[at].alone;
        let peaks: Vec<At> =
            line.iter().zip(&self.points).map(|(at, p)| [at[0], place.y(p.top.rate)]).collect();
        let [slopes, steeps] = [&line, &peaks].map(|line| slopes(line, alone));
        // what came after the moment that is shown has not been yet
        let light = |x: f32| if then.is_some_and(|then| x > then + 0.1) { 0.35 } else { 1.0 };
        let wide = grain(self.pixel);
        // dots have no light to spare
        let columns = if dots { 0 } else { ((place.right - place.left) / wide) as usize };
        let mut at = 0;
        for column in 0..columns {
            let x = place.left + (column as f32 + 0.5) * wide;
            while line.get(at + 1).is_some_and(|next| next[0] < x) {
                at += 1;
            }
            if line.get(at + 1).is_none() {
                break;
            }
            if line[at][0] > x || alone(at + 1) {
                continue;
            }
            let high = |line: &[At], slopes: &[f32]| {
                let ([from, a], [to, b]) = (line[at], line[at + 1]);
                let part = (x - from) / (to - from);
                bend(part, to - from, [a, b], [slopes[at], slopes[at + 1]])
            };
            let (top, peak) = (high(&line, &slopes), high(&peaks, &steeps));
            let shown = light(x) * curve.open([x, top]);
            let fill = FILL.map(|(depth, alpha)| {
                let y = top + (foot - top) * depth;
                (y, color(y), alpha * shown)
            });
            curve.column(x, wide, fill);
            // and how high it went in between, where one point stands for many
            if top - peak > 0.05 {
                // out of nothing, as the two part
                let shown = light(x) * curve.open([x, peak]) * ((top - peak) / 0.6).min(1.0);
                let haze = [top, peak].into_iter().zip(HAZE);
                curve.column(x, wide, haze.map(|(y, alpha)| (y, color(y), alpha * shown)));
            }
        }
        for (at, pair) in line.windows(2).enumerate() {
            let [a, b] = [pair[0], pair[1]];
            if alone(at + 1) || b[0] <= place.left || a[0] >= place.right {
                continue;
            }
            let wide = b[0] - a[0];
            let part = |x: f32| ((x - a[0]) / wide).clamp(0.0, 1.0);
            let on = |part: f32| {
                [a[0] + wide * part, bend(part, wide, [a[1], b[1]], [slopes[at], slopes[at + 1]])]
            };
            // only what is between the two ends is seen
            let (first, end) = (part(place.left), part(place.right));
            let light = light(b[0]);
            let bends = (wide * (end - first) / BEND[usize::from(dots)]).ceil().max(1.0) as i32;
            let mut from = on(first);
            for step in 1..=bends {
                let to = on(first + (end - first) * step as f32 / bends as f32);
                curve.stroke(from, to, 0.5, color(to[1]), 0.95 * light * curve.open(to));
                from = to;
            }
        }
        if let Some(x) = then {
            let y = place.y(app.body.rate());
            self.curve.line([x, 0.5], [x, foot], 0.3, theme.accent, 0.8);
            self.curve.glow([x, y], 0.8, 5.0, theme.accent, 0.4);
            self.curve.disc([x, y], 0.9, theme.accent, 1.0);
        }
        if let Some(point) = self.found(app, place) {
            let color = heat(theme, point.rate);
            let [x, y] = [place.x(point.at), place.y(point.rate)];
            self.curve.line([x, 0.5], [x, foot], 0.3, theme.text, 0.35);
            self.curve.glow([x, y], 0.8, 4.0, color, 0.35);
            self.curve.disc([x, y], 0.9, color, 1.0);
        }
    }

    /// How many lines for games there are to be: the first has a row that is empty without it.
    fn rows(&self) -> f32 {
        self.games.len().max(1) as f32
    }

    /// The games that are played in what is seen, in an order that time does not change.
    fn find_games(&mut self, most: usize) {
        self.games.clear();
        for (name, _) in self.points.iter().flat_map(|point| &point.games) {
            if !self.games.contains(name) {
                self.games.push(name.clone());
            }
        }
        self.games.sort_unstable();
        self.games.truncate(most);
    }

    /// A fine line below the curve for as long as a game was played. It is as even as the game
    /// was: a stutter is a small peak, higher the longer it was.
    fn trail(&mut self, app: &Pulse, theme: &Theme, place: Place, foot: f32, game: &str) {
        let then = app.then().map(|then| place.x(then.at));
        let x = |point: &Point| place.x(point.at);
        let wait = |point: &Point| {
            point.games.iter().find(|(name, _)| **name == *game).map(|(_, wait)| *wait)
        };
        let late = self.points.iter().filter_map(|point| Some((x(point), wait(point)?)));
        let late: Vec<At> =
            late.filter(|(_, wait)| *wait > 0.0).map(|(x, wait)| [x, bad(wait)]).collect();
        let mut near = 0;
        for pair in self.points.windows(2) {
            let played = !pair[1].alone && pair.iter().all(|point| wait(point).is_some());
            let [from, to] = [x(&pair[0]).max(place.left), x(&pair[1]).min(place.right)];
            if !played || to <= from {
                continue;
            }
            let pieces = ((to - from) / (PEAK / 3.0)).ceil();
            let mut last: Option<At> = None;
            for piece in 0..=pieces as i32 {
                let x = from + (to - from) * piece as f32 / pieces;
                while late.get(near).is_some_and(|peak| peak[0] < x - 3.0 * PEAK) {
                    near += 1;
                }
                let around = late[near..].iter().take_while(|peak| peak[0] < x + 3.0 * PEAK);
                let high = around.map(|[at, bad]| bad * (-((x - at) / PEAK).powi(2)).exp());
                let high = high.fold(0.0, f32::max);
                let here = [x, foot - high * 3.0];
                if let Some(last) = last.replace(here) {
                    let color =
                        theme.dim.mix(warmth(theme, 0.2 + 0.35 * high), high.min(0.5) * 2.0);
                    let light = if then.is_some_and(|then| x > then + 0.1) { 0.35 } else { 1.0 };
                    self.curve.stroke(last, here, 0.36, color, (0.6 + 0.35 * high) * light);
                }
            }
        }
    }

    /// The highest points say what made them.
    fn paint_peaks(&self, app: &Pulse, canvas: &mut Canvas<'_>, place: Place) {
        let theme = canvas.theme();
        let units = canvas.units();
        let points = &self.points;
        let words = self.curve.words().map(|[from, to]| {
            let ([left, top], [right, foot]) = (units.cells(from), units.cells(to));
            Rect::new(left as i32, top as i32, (right - left) as i32 + 2, (foot - top) as i32)
        });
        let mut taken: Vec<Rect> = words.into_iter().collect();
        let then = app.then().map(|then| units.cells([place.x(then.at), 0.0])[0] as i32);
        taken.extend(then.map(|x| Rect::new(x, 0, 2, canvas.height())));
        let mut tops: Vec<usize> = (0..points.len())
            .filter(|&at| {
                let rate = points[at].top.rate;
                // the highest for a while around it, and no peak that is still growing
                let near = at.saturating_sub(12)..(at + 13).min(points.len());
                rate >= Zone::Easy.from() + 8.0
                    && at + 2 < points.len()
                    && near.into_iter().all(|other| points[other].top.rate <= rate)
            })
            .collect();
        tops.sort_by(|&a, &b| points[b].top.rate.total_cmp(&points[a].top.rate));
        for at in tops {
            let moment = &points[at].top;
            let Some(cause) = moment.causes.first() else { continue };
            let text = format!("{} +{:.0}", cause.name, cause.beats);
            let columns = width::of_text(&text);
            let [x, y] = units.cells([place.x(points[at].at), place.y(moment.rate)]);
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
    /// and when that was.
    fn words(app: &Pulse, theme: &Theme, point: &Point, now: f64, room: i32) -> Words {
        let moment = &point.top;
        let past = (now - moment.at) as f32;
        let when = if past < 100.0 {
            ago(past)
        } else {
            when(app.zone.show(moment.at), app.zone.show(now))
        };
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
        let worst = point.games.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((name, wait)) = worst.filter(|(_, wait)| *wait > 0.0) {
            let of = if point.games.len() > 1 { format!("{name}: ") } else { String::new() };
            let text = format!("{of}stutter of {:.0} ms   ", wait * 1e3);
            if words.wide() + width::of_text(&text) + width::of_text(&when) <= room {
                words.say(text, warmth(theme, 0.7), false);
            }
        }
        words.say(when, theme.dim, false);
        words
    }

    /// Where the words of the point under the pointer stand: beside the line that marks it, on
    /// the side with more room.
    fn said(
        &self,
        app: &Pulse,
        theme: &Theme,
        w: i32,
        units: Units,
        place: Place,
    ) -> Option<(Words, At)> {
        let point = self.found(app, place)?;
        let x = units.cells([place.x(point.at), 0.0])[0];
        let [before, after] = [x - 2.0 - NAMES as f32, (w - MARGIN) as f32 - x - 2.0];
        let words = Self::words(app, theme, point, app.seen(), before.max(after) as i32);
        let x = if after >= before { x + 2.0 } else { x - 2.0 - words.wide() as f32 };
        Some((words, [x.max(0.0), 0.0]))
    }

    /// The clock along the foot, at whole minutes or hours of it.
    fn paint_times(app: &Pulse, canvas: &mut Canvas<'_>, place: Place) {
        let theme = canvas.theme();
        let (units, y) = (canvas.units(), canvas.height() as f32 - 1.0);
        let far = |seconds: &&i64| **seconds as f32 * place.pace >= 24.0;
        let Some(&every) = TIMES.iter().find(far) else { return };
        // the first one is on the wall what the others are: midnight, not one in the morning
        let (from, now) = (app.zone.local(place.from()), app.zone.local(place.now));
        let ahead = now - place.now;
        // the one that is shown goes before the others
        let mut taken = f32::NEG_INFINITY;
        if let Some(then) = app.then() {
            taken = units.cells([place.x(then.at), 0.0])[0];
            let ink = TextStyle { fg: theme.accent, bg: theme.panel_bg, bold: false };
            let (least, most) = (NAMES as f32 + 4.0, (canvas.width() - MARGIN) as f32 - 4.0);
            let at = [taken.clamp(least, most.max(least)), y];
            canvas.free_text(at, &clock(app.zone.show(then.at)), ink, Anchor::Middle);
        }
        let mut at = (from / every as f64).ceil() as i64 * every;
        while at as f64 <= now {
            let shown = app.zone.show(at as f64 - ahead);
            let text = match every {
                60.. => format!("{:02}:{:02}", shown.hour, shown.minute),
                _ => format!("{:02}:{:02}:{:02}", shown.hour, shown.minute, shown.second),
            };
            let x = units.cells([place.x(at as f64 - ahead), 0.0])[0];
            let half = text.len() as f32 / 2.0;
            let inside = x - half >= NAMES as f32 && x + half <= (canvas.width() - MARGIN) as f32;
            if inside && (x - taken).abs() >= half + 6.0 {
                let ink = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
                canvas.free_text([x, y], &text, ink, Anchor::Middle);
            }
            at += every;
        }
    }
}

impl Widget<Pulse> for PastView {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { captures_mouse: true, ..Flags::default() }
    }

    /// It creeps: painting it for each frame would show the same picture many times.
    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        if self.sight.is_moving() || self.lanes != self.rows() || self.beyond(cx.rect().w).is_some()
        {
            return cx.app.now.to_bits();
        }
        let creeps = (cx.app.now * f64::from(self.pace.max(0.05) / self.pixel) * 4.0) as u64;
        // the moment that is shown moves with it, or under somebody's hand by itself
        let then = cx.app.then().map(|then| if then.held { then.at.to_bits() } else { 0 });
        let mut all = DefaultHasher::new();
        (creeps, then, self.sight.is_away()).hash(&mut all);
        all.finish()
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, ()>) {
        self.pixel = 2.0 / cx.ui.cell_pixels().w.max(1) as f32;
        let seconds = (cx.app.now - self.last).clamp(0.0, 0.1);
        self.last = cx.app.now;
        let step = seconds as f32 / OPENS;
        self.lanes += (self.rows() - self.lanes).clamp(-step, step);
        let known = cx.app.known();
        self.sight.glide(seconds, known);
        if let Some(by) = self.beyond(cx.ui.rect().w) {
            // held beyond an end it draws the time along
            self.sight.slide(by * seconds, known);
            let rect = cx.ui.rect();
            let place = self.place(cx.app, Units::of(cx.ui.units(), rect.w, rect.h - 2));
            self.drag(cx, place.at(self.pointed.unwrap_or(place.left)));
        }
        if let Some(then) = cx.app.then().filter(|_| !self.held) {
            self.sight.follow(then.at, known);
        }
        cx.app.away = self.sight.is_away();
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, ()>, event: &MouseEvent) -> bool {
        let x = cx.ui.units_at(event)[0];
        let rect = cx.ui.rect();
        let place = self.place(cx.app, Units::of(cx.ui.units(), rect.w, rect.h - 2));
        let known = cx.app.known();
        cx.ui.repaint();
        self.pointed = Some(x);
        let by = match event.kind {
            MouseKind::WheelUp | MouseKind::WheelLeft => -1.0,
            MouseKind::WheelDown | MouseKind::WheelRight => 1.0,
            _ => 0.0,
        };
        let sideways = matches!(event.kind, MouseKind::WheelLeft | MouseKind::WheelRight);
        if by != 0.0 {
            if sideways || event.shift {
                self.sight.slide(by * SLIDE, known);
            } else {
                let after = (place.right - x.max(place.left)) / (place.right - place.left);
                self.sight.zoom(STEP.powf(by), f64::from(after.max(0.0)), known);
            }
            return true;
        }
        if event.kind == MouseKind::Press && event.button == 0 && x >= place.left {
            self.held = true;
        }
        if self.held {
            // a release may have been lost on its way
            self.held = event.kind != MouseKind::Release && event.button == 0;
            self.drag(cx, place.at(x));
            return true;
        }
        false
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Pulse, ()>, _to: WidgetId) {
        self.pointed = None;
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let units = canvas.units();
        // under it the times, and an empty row
        let mut place = self.place(app, units.of(w, h - 2));
        self.pace = place.pace;
        let record = app.record.read().unwrap_or_else(PoisonError::into_inner);
        // a little more than is seen, for the line that comes in at the left
        let from = place.from() - f64::from(4.0 / place.pace).max(GAP);
        // by steps, so that it does not shimmer as one looks closer
        let every = f64::from(FINE / place.pace).log2().floor().exp2();
        let moments = moments(&record, &app.live().0.history, from);
        // the newest comes in at the right, unless that is not where it is now
        let until = if self.sight.is_away() { place.now + every } else { f64::INFINITY };
        gather(&mut self.points, up_to(moments, until), every);
        drop(record);
        self.find_games(((h / 3 - 1).max(1) as usize).min(3));
        // each game but the first takes a row of the curve's
        place.height -= (self.lanes - 1.0) * units.row;

        self.curve.begin(canvas);
        let words = self.said(app, theme, w, units, place);
        if let Some((words, at)) = &words {
            self.curve.leave(words.room(*at, units));
        }
        self.draw(app, canvas, place);
        // in the empty row between the curve and the times, and those above it
        let games = std::mem::take(&mut self.games);
        let row = |at: usize| h as f32 - 1.0 - self.lanes + at as f32;
        let rows: Vec<f32> =
            (0..games.len()).map(row).take_while(|row| *row < h as f32 - 1.5).collect();
        for (game, row) in games.iter().zip(&rows) {
            self.trail(app, theme, place, (row + 0.7) * units.row, game);
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let curve = self.curve.drawn();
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
        for (game, row) in games.iter().zip(&rows) {
            let style = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
            let name = if games.len() > 1 { &shortened(game, NAMES - 1) } else { "game" };
            canvas.free_text([0.5, *row], name, style, Anchor::Start);
        }
        self.games = games;
        Self::paint_times(app, canvas, Place { height: 0.0, ..place });
        self.paint_peaks(app, canvas, place);
        if let Some((words, at)) = words {
            words.paint(canvas, at);
        }
    }

    fn hover_item(&self, _cx: &View<'_, Pulse>, x: i32, _y: i32) -> Option<u64> {
        Some(x as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(at: f64, rate: f32) -> Moment {
        Moment { at, rate, tall: 0.0, uneven: 0.0, causes: Vec::new(), games: Vec::new() }
    }

    #[test]
    fn what_can_not_be_told_apart_is_one_point_that_keeps_its_peak() {
        let all: Vec<Moment> = (0..40)
            .map(|n| Moment {
                games: match n {
                    21 => vec![("Quake".into(), 0.2), ("Doom".into(), 0.0)],
                    20..25 => vec![("Quake".into(), 0.0)],
                    _ => Vec::new(),
                },
                ..moment(1000.0 + n as f64 * 5.0, if n == 13 { 170.0 } else { 60.0 })
            })
            .collect();
        let mut points = Vec::new();
        gather(&mut points, all.iter(), 50.0);
        assert_eq!(points.len(), 4);
        assert_eq!((points[1].rate, points[1].top.rate), (71.0, 170.0));
        assert_eq!((points[0].rate, points[0].top.rate), (60.0, 60.0));
        let played = [("Quake".into(), 0.2), ("Doom".into(), 0.0)];
        assert_eq!(points.iter().map(|p| p.games.len()).collect::<Vec<_>>(), [0, 0, 2, 0]);
        assert_eq!(points[2].games, played);
        // the same ones belong together wherever the first is
        gather(&mut points, all[3..].iter(), 50.0);
        assert_eq!((points.len(), points[1].rate), (4, 71.0));
        // closer up each is a point of its own
        gather(&mut points, all.iter(), 1.0);
        assert_eq!(points.len(), 40);
    }

    #[test]
    fn the_curve_goes_on_to_the_first_moment_after_the_view() {
        let all: Vec<Moment> = (0..5).map(|n| moment(n as f64 * 5.0, 60.0)).collect();
        let last = |until: f64| up_to(all.iter(), until).last().map(|moment| moment.at);
        assert_eq!([last(7.0), last(10.0), last(99.0)], [Some(10.0), Some(15.0), Some(20.0)]);
    }

    #[test]
    fn the_curve_has_no_corner_and_never_leaves_what_was_measured() {
        let line = [[0.0, 5.0], [4.0, 5.0], [8.0, 1.0], [16.0, 0.0], [18.0, 7.0], [22.0, 9.0]];
        let slopes = slopes(&line, |_| false);
        for (at, pair) in line.windows(2).enumerate() {
            let ([x, y], [to_x, to_y]) = (pair[0], pair[1]);
            let on = |t| bend(t, to_x - x, [y, to_y], [slopes[at], slopes[at + 1]]);
            assert_eq!([on(0.0), on(1.0)], [y, to_y]);
            let all: Vec<f32> = (0..=20).map(|step| on(step as f32 / 20.0)).collect();
            assert!(all.iter().all(|h| (y.min(to_y) - 1e-3..=y.max(to_y) + 1e-3).contains(h)));
            // as steep at its end as the next one begins
            let steep = (on(1.0) - on(0.999)) / (0.001 * (to_x - x));
            assert!((steep - slopes[at + 1]).abs() < 0.05, "{at}: {steep} {slopes:?}");
        }
        assert!(slopes[2] < 0.0 && slopes[4] > 0.0, "{slopes:?}");
    }

    #[test]
    fn a_time_nobody_recorded_is_no_line() {
        let all = [0.0, 5.0, 10.0, 400.0, 405.0].map(|at| moment(at, 60.0));
        let mut points = Vec::new();
        gather(&mut points, all.iter(), 1.0);
        let alone: Vec<bool> = points.iter().map(|point| point.alone).collect();
        assert_eq!(alone, [false, false, false, true, false]);
    }
}
