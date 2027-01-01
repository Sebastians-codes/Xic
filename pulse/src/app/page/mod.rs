//! A page in the place of the field: more about a program, what happened while nobody looked, what
//! the battery went to, and how games ran. Each says what is on it (a [`Sheet`]), and here it is
//! laid out, drawn and chosen from, the same way for all: a large thin figure with a few words
//! beside it, what goes along time, and lists.

mod about;
pub mod away;
mod battery;
mod games;
mod keys;

use std::collections::HashMap;
use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::{Camera, Units};
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect};

use super::Pulse;
use super::curve::{self, Ink};
use super::glide::{Light, between, go, part, quick};
use super::head::MARGIN;
use super::list::{clear, cut};
use super::offer::On;
use super::pages::takers;
use super::sketch::{At, Shelf, Sketch};
use super::strip::StripEvent;
use super::vivid::{SPAN, Who};

/// Rows before what goes along time: the figure and the words beside it, with an empty one on
/// each side.
const HEAD: i32 = 5;
/// Columns between what stands beside each other.
const GAP: i32 = 3;
/// Columns something that goes along time has at least where several are beside each other, and
/// rows at most and at least.
const TILE: i32 = 36;
const ROWS: [i32; 2] = [14, 2];
/// Rows of curves that are worth more than a list more.
const GOOD: i32 = 6;
/// Rows from which a page has room for more than it must say.
const TALL: i32 = 44;
/// Lists there are at most. The first two stand beside each other, and the others below those.
const LISTS: usize = 4;
/// Lines that one of the others is to have, if it has so many.
const SOME: i32 = 9;
/// Lines of a list that are worth more than a higher curve.
const LINES: i32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The chosen program.
    About,
    /// What happened in the last day.
    Away,
    Battery,
    Games,
    /// What each key does.
    Keys,
}

/// What a place on a page does when it is pressed.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The same as a key.
    Press(char),
    /// Goes to a moment of the past, and who it was about.
    Visit(f64, Option<Arc<str>>),
    /// Goes there as the strip of the day does, and the page stays.
    Travel(StripEvent),
    Choose(Arc<str>),
    Process(Arc<str>, i32),
    /// Answers what is asked about the program.
    Answer(usize),
}

/// Where a press on a curve leads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visit {
    #[default]
    Nowhere,
    /// To that moment, for which the page makes way.
    There,
    /// One goes along it as along the strip of the day, and the page follows.
    Along,
}

/// Some letters in one ink.
pub type Bit = (String, Color, bool);

/// A line of a list: what is at its left, and what ends at some columns, counted from the right.
#[derive(Clone, Default)]
pub struct Line {
    /// What tells it from the others: with another place in the list it glides there.
    pub key: String,
    pub bits: Vec<Bit>,
    pub ends: Vec<(i32, Bit)>,
    /// What is pressed with it. Without it, it can't be chosen.
    pub act: Option<Act>,
    /// How long a line it has in the column for those, 0 to 1.
    pub bar: Option<(f32, Color)>,
}

impl Line {
    pub fn of(key: impl Into<String>, bits: Vec<Bit>) -> Self {
        Self { key: key.into(), bits, ..Self::default() }
    }
}

#[derive(Default)]
pub struct List {
    pub lines: Vec<Line>,
    /// The column of the bars: where it begins, and where it ends, counted from the right.
    pub bars: Option<[i32; 2]>,
}

/// One value over time.
pub struct Curve<'a> {
    /// How high it is at so many moments, 0 to 1. Where nobody knows there is none.
    pub points: Vec<(f64, Option<f32>)>,
    pub color: Box<dyn Fn(f32) -> Color + 'a>,
    /// There is light under it.
    pub fills: bool,
}

/// Something over time.
pub struct Tile<'a> {
    pub name: &'static str,
    /// What is said of it beside its name, and at the right if there is room.
    pub said: Vec<Bit>,
    pub end: Vec<Bit>,
    pub times: [f64; 2],
    pub curves: Vec<Curve<'a>>,
    /// What is said of a moment instead, while the pointer is there.
    pub at: Box<dyn Fn(f64) -> Vec<Bit> + 'a>,
    pub visit: Visit,
    /// How much of the curves is seen.
    pub seen: f32,
}

#[derive(Default)]
pub struct Sheet<'a> {
    /// Digits and `:.+%`.
    pub figure: Option<(String, Color)>,
    pub title: Vec<Bit>,
    /// Two at most.
    pub notes: Vec<Vec<Bit>>,
    pub tiles: Vec<Tile<'a>>,
    /// The first two stand beside each other, and the others below them in turn: an empty one keeps
    /// the place of each.
    pub lists: Vec<List>,
    /// Where three would stand beside each other, the first of two has the room of two.
    pub first_wide: bool,
    /// All curves stand below each other, along the same time.
    pub stacked: bool,
}

/// How many beside each other, in so many columns.
fn beside(wide: i32) -> i32 {
    ((wide + GAP) / (TILE + GAP)).clamp(1, 3)
}

/// Of so many rows of curves how many are shown, the rows of cells each has, and those that are
/// left for the lists: the first ones have so many lines, and all of them `more`.
fn fit(left: i32, rows: i32, [lines, more]: [i32; 2]) -> [i32; 3] {
    let [most, least] = ROWS;
    let each = (GOOD..=most).rev().find(|each| left - rows * (each + 2) >= more);
    if let Some(each) = each.filter(|_| rows > 0) {
        return [rows, each, left - rows * (each + 2)];
    }
    for shown in (1..=rows).rev() {
        // the name of each above it, and an empty row below
        let room = |each: &i32| left - shown * (each + 2);
        let all = (least + 1..=most).rev().find(|each| room(each) >= lines);
        let some = || (least..=most).rev().find(|each| room(each) >= lines.min(LINES));
        if let Some(each) = all.or_else(some) {
            return [shown, each, room(&each)];
        }
    }
    [0, 0, left.max(0)]
}

/// Where each of so many stands, in a grid of `beside`; the last one takes what is left of its row.
fn grid(count: usize, beside: usize, wide: i32) -> Vec<[i32; 2]> {
    let each = (wide - GAP * (beside as i32 - 1)) / beside as i32;
    (0..count)
        .map(|nth| {
            let from = (nth % beside) as i32 * (each + GAP);
            let ends = nth + 1 == count || (nth + 1).is_multiple_of(beside);
            [from, if ends { wide } else { from + each }]
        })
        .collect()
}

/// Where lists of so many lines stand in so many columns and `room` rows: the column, the first row
/// and how many there are.
fn stack(lines: &[i32], columns: usize, room: i32) -> Vec<(usize, i32, i32)> {
    let mut used = vec![0; columns];
    let place = |(nth, &lines): (usize, &i32)| {
        let (column, first) = (nth % columns, nth < columns);
        let from = if used[column] == 0 { 0 } else { used[column] + 1 };
        // a head with a line or two below it says nothing
        let rows = if first || room - from >= lines.min(4) { lines.min(room - from) } else { 0 };
        if rows > 0 {
            used[column] = from + rows;
        }
        (column, from, rows.max(0))
    };
    lines.iter().enumerate().map(place).collect()
}

/// A line as it is seen: on its way to its place, coming up or going out.
struct Place {
    at: f32,
    there: f32,
    line: Line,
}

/// Writes at a place that may lie between two cells.
fn put(canvas: &mut Canvas<'_>, [x, y]: At, text: &str, ink: TextStyle) {
    if [x, y].iter().all(|at| (at - at.round()).abs() < 0.02) {
        canvas.text(x.round() as i32, y.round() as i32, text, ink);
    } else {
        canvas.free_text([x, y], text, ink, Anchor::Start);
    }
}

/// Words that are written over what is drawn.
struct Said {
    at: At,
    end: i32,
    bits: Vec<Bit>,
    seen: f32,
    bg: Color,
}

#[derive(Default)]
pub struct PageView {
    sketch: Sketch,
    pixel: f32,
    said: Vec<Said>,
    /// What can be pressed, as it was painted.
    spots: Vec<(Rect, Act)>,
    /// Where it says what can be done with the program.
    deeds: Rect,
    /// Where the curves are, and which times they show.
    fields: Vec<(Rect, [f64; 2], Visit)>,
    /// The lines of the first list that can be chosen: the row each is in.
    rows: Vec<(usize, Act)>,
    chosen: usize,
    /// Of each list where it is, the first line that is shown, and that on its way.
    areas: [Rect; LISTS],
    tops: [usize; LISTS],
    scroll: [f32; LISTS],
    /// The first row of each on its way, and the most lines it had: it keeps the room for them, so
    /// that nothing else moves as they come and go.
    from: [Option<f32>; LISTS],
    had: [i32; LISTS],
    size: (i32, i32),
    places: HashMap<(usize, String), Place>,
    /// How many lists there were: with another number they stand elsewhere, and begin anew.
    lists: usize,
    pointer: Option<Point>,
    /// The curve that one goes along: where it is, and its times.
    grip: Option<(Rect, [f64; 2])>,
    beam: Light,
    breath: Light,
    /// Which page it is and of whom, and how much of what it was told is seen.
    of: Option<(Kind, Option<Who>)>,
    fresh: f32,
    /// The columns that the large figure takes, on their way.
    indent: f32,
    last: f64,
    painted: f64,
    moving: bool,
    /// Units a second that a curve moves.
    pace: f32,
}

impl Styled for PageView {}

/// Whether what it shows was told already.
fn is_told(app: &Pulse, kind: Kind) -> bool {
    let pages = &app.pages;
    match kind {
        Kind::About => pages.about.as_ref().map(|(who, _)| who) == app.who().as_ref(),
        Kind::Away => pages.events.is_some(),
        Kind::Battery => pages.battery.is_some(),
        Kind::Games => pages.games.is_some(),
        Kind::Keys => true,
    }
}

impl PageView {
    fn sheet<'a>(app: &'a Pulse, kind: Kind, canvas: &Canvas<'a>) -> Sheet<'a> {
        let (theme, wide) = (canvas.theme(), canvas.width() - 2 * MARGIN);
        match kind {
            Kind::About => about::sheet(app, theme, canvas.height() >= TALL),
            Kind::Away => away::sheet(app, theme),
            Kind::Battery => battery::sheet(app, theme, wide, canvas.height() >= TALL),
            Kind::Games => games::sheet(app, theme, wide),
            Kind::Keys => keys::sheet(app, theme, wide),
        }
    }

    fn go(&mut self, by: isize) {
        let last = self.rows.len().saturating_sub(1);
        self.chosen = self.chosen.saturating_add_signed(by).min(last);
        let Some((row, _)) = self.rows.get(self.chosen) else { return };
        let room = self.areas[0].h.max(1) as usize;
        // the line above it says what it belongs to
        self.tops[0] = self.tops[0].clamp((row + 1).saturating_sub(room), row.saturating_sub(1));
    }

    fn act_at(&self, at: Point) -> Option<Act> {
        let spot = self.spots.iter().find(|(rect, _)| rect.contains(at.x, at.y));
        spot.map(|(_, act)| act.clone()).or_else(|| {
            let (_, moment, visit) = self.moment(at)?;
            match visit {
                Visit::Nowhere => None,
                Visit::There => Some(Act::Visit(moment, None)),
                Visit::Along => Some(Act::Travel(StripEvent::Go { at: moment, held: false })),
            }
        })
    }

    /// Goes along a curve as long as it is held. Answers whether it is.
    fn go_along(&mut self, cx: &mut Cx<'_, Pulse, Act>, event: &MouseEvent, at: Point) -> bool {
        if event.kind == MouseKind::Press && event.button == 0 {
            let field = self.fields.iter().find(|(rect, ..)| rect.contains(at.x, at.y));
            let along = field.filter(|(.., visit)| *visit == Visit::Along);
            self.grip = along.map(|(rect, times, _)| (*rect, *times));
        }
        let Some((rect, [from, to])) = self.grip else { return false };
        // a release may have been lost on its way
        let held = event.kind != MouseKind::Release && event.button == 0;
        let x = cx.ui.units_at(event)[0] / 2.0 - rect.x as f32;
        let part = f64::from(x / rect.w.max(1) as f32).clamp(0.0, 1.0);
        cx.ui.emit(Act::Travel(StripEvent::Go { at: from + (to - from) * part, held }));
        if !held {
            self.grip = None;
        }
        true
    }

    /// The times of the curves at a place, which of them it is, and where a press there leads.
    fn moment(&self, at: Point) -> Option<([f64; 2], f64, Visit)> {
        let found = self.fields.iter().find(|(rect, ..)| rect.contains(at.x, at.y));
        let &(rect, times, visit) = found?;
        let part = (f64::from(at.x - rect.x) + 0.5) / f64::from(rect.w.max(1));
        Some((times, times[0] + (times[1] - times[0]) * part, visit))
    }

    fn say(&mut self, at: At, end: i32, bits: Vec<Bit>, seen: f32, bg: Color) {
        self.said.push(Said { at, end, bits, seen, bg });
    }

    /// One that goes along time, in `area`: its name, and the curves below it.
    fn paint_tile(
        &mut self,
        app: &Pulse,
        canvas: &Canvas<'_>,
        tile: Tile<'_>,
        area: Rect,
        seen: f32,
    ) {
        let (theme, units) = (canvas.theme(), canvas.units());
        let (bg, seen) = (theme.panel_bg, seen * tile.seen);
        let [left, top] = units.of(area.x, area.y + 1);
        let [right, foot] = units.of(area.right(), area.bottom());
        let foot = foot - 0.3;
        self.sketch.line([left, foot], [right, foot], 0.2, theme.dim, 0.35);
        let [from, to] = tile.times;
        let x = |at: f64| left + (right - left) * ((at - from) / (to - from)) as f32;
        let live = to - from <= SPAN;
        // the last minute ends with it
        let then = app.then().filter(|_| !live).map(|then| x(then.at));
        let light = |at: f32| match then {
            Some(then) if at > then => 0.35,
            // what was lately is the brightest, and it goes as it comes: out of nothing
            _ if live => between(at, left - 2.0, left + (right - left) * 0.6).max(0.1),
            _ => 1.0,
        };
        self.sketch.fade(seen);
        for curve in &tile.curves {
            let points: Vec<_> = curve.points.iter().map(|(at, high)| (x(*at), *high)).collect();
            let (color, fills, pixel) = (&*curve.color, curve.fills, self.pixel);
            let ink = Ink { color, light: &light, fills, pixel };
            curve::draw(&mut self.sketch, [[left, top + 0.4], [right, foot - 0.2]], &points, &ink);
        }
        if let Some(then) = then.filter(|then| (left..=right).contains(then)) {
            self.sketch.line([then, top], [then, foot], 0.3, theme.accent, 0.8);
        }
        let pointed = self.pointer.and_then(|at| self.moment(at));
        let pointed = pointed.filter(|(times, ..)| *times == tile.times).map(|(_, at, _)| at);
        let mut said = vec![(format!("{}  ", tile.name), theme.dim, false)];
        let row = area.y as f32;
        let wide = |bits: &[Bit]| bits.iter().map(|(text, ..)| width::of_text(text)).sum::<i32>();
        if let Some(at) = pointed {
            let x = x(at);
            self.sketch.line([x, top], [x, foot], 0.3, theme.text, 0.4);
            said.extend((tile.at)(at));
            // when that was stands last, and others say it too
            if wide(&said) > area.w {
                said.pop();
            }
        } else {
            said.extend(tile.said);
            let long = wide(&tile.end);
            if wide(&said) + 2 + long <= area.w {
                let at = [(area.right() - long) as f32, row];
                self.say(at, area.right(), tile.end, seen, bg);
            }
        }
        self.sketch.fade(1.0);
        self.say([area.x as f32, row], area.right(), said, seen.max(0.0), bg);
    }

    /// A list, whose lines glide to their places.
    fn paint_list(
        &mut self,
        canvas: &mut Canvas<'_>,
        (nth, list): (usize, List),
        (area, from): (Rect, f32),
        [seen, seconds]: [f32; 2],
    ) {
        let (theme, units) = (canvas.theme(), canvas.units());
        let (glides, ground) = (canvas.has_shapes(), theme.overlay_ground());
        self.areas[nth] = area;
        self.tops[nth] =
            self.tops[nth].min(list.lines.len().saturating_sub(area.h.max(0) as usize));
        let top = self.tops[nth] as f32;
        self.moving |=
            go(&mut self.scroll[nth], top, if glides { quick(seconds) } else { 1.0 }, 0.01);
        let (slow, soft) = (part(seconds).max(quick(seconds) * 0.6), part(seconds * 1.6));
        let mut order = HashMap::new();
        for (row, line) in list.lines.into_iter().enumerate() {
            if nth == 0
                && let Some(act) = &line.act
            {
                self.rows.push((row, act.clone()));
            }
            order.insert(line.key.clone(), row);
            let (key, row) = ((nth, line.key.clone()), row as f32);
            let place = self.places.entry(key).or_insert(Place {
                at: row,
                there: 0.0,
                line: Line::default(),
            });
            place.line = line;
            self.moving |= go(&mut place.at, row, if glides { slow } else { 1.0 }, 0.02);
            self.moving |= go(&mut place.there, 1.0, if glides { soft } else { 1.0 }, 0.01);
        }
        // one that is gone goes out where it was
        let mut going = false;
        self.places.retain(|key, place| {
            let goes = key.0 == nth && !order.contains_key(&key.1);
            going |= goes;
            !goes || glides && go(&mut place.there, 0.0, soft, 0.02)
        });
        self.moving |= going;

        let pointed = self.pointer.filter(|at| area.contains(at.x, at.y));
        let (mut said, mut spots) = (Vec::new(), Vec::new());
        // two that change places do not run through each other, and what goes out makes way
        let mut places: Vec<_> = self.places.iter().filter(|(key, _)| key.0 == nth).collect();
        places.sort_by_key(|((_, key), _)| order.get(key).copied().unwrap_or(usize::MAX));
        let at: Vec<f32> = places.iter().map(|(_, place)| place.at - self.scroll[nth]).collect();
        let clear = clear(&at, glides);
        for ((_, place), clear) in places.into_iter().zip(clear) {
            let y = place.at - self.scroll[nth];
            // it goes out under what is above it, and below
            let open = between(y, -0.8, 0.0) * between(area.h as f32 - y, 0.2, 1.0);
            let seen = seen * clear * place.there * if glides { open } else { open.floor() };
            if seen <= 0.0 {
                continue;
            }
            let (line, y) = (&place.line, from + y);
            let row = Rect::new(area.x, y.round() as i32, area.w, 1);
            let mut bg = theme.panel_bg;
            if let Some(act) = &line.act {
                if place.there > 0.5 {
                    spots.push((row, act.clone()));
                }
                let here = pointed.is_some_and(|at| at.y == row.y);
                let chosen = nth == 0 && self.beam.on(place.at) > 0.5;
                if !glides && (here || chosen) {
                    bg = if chosen { ground.lifted(14) } else { ground };
                    canvas.fill_rect(row, bg);
                }
            }
            let end = area.right();
            let mut room = end;
            for (column, bit) in &line.ends {
                let at = end - column - width::of_text(&bit.0);
                said.push(Said { at: [at as f32, y], end, bits: vec![bit.clone()], seen, bg });
                room = room.min(at - 1);
            }
            let bars = list.bars.filter(|[from, to]| area.w - from - to >= 4);
            if let (Some([from, to]), Some((long, color))) = (bars, line.bar) {
                let middle = (y + 0.5) * units.row;
                let [from, to] = [area.x + from, end - to].map(|x| units.of(x, 0)[0]);
                room = room.min(area.x + bars.map_or(0, |bars| bars[0]) - 1);
                self.sketch.fade(seen);
                let long = (to - from) * long.clamp(0.0, 1.0);
                // where there are only dots a line begins a character after the one before it
                let begin = from + long + if self.sketch.dots() { 2.0 } else { 1.2 };
                if begin < to {
                    self.sketch.line([begin, middle], [to, middle], 0.2, theme.dim, 0.35);
                }
                if long > 0.3 {
                    self.sketch.line([from, middle], [from + long, middle], 0.9, color, 0.9);
                }
                self.sketch.fade(1.0);
            }
            said.push(Said {
                at: [area.x as f32, y],
                end: room,
                bits: line.bits.clone(),
                seen,
                bg,
            });
        }
        self.said.extend(said);
        self.spots.extend(spots);
    }

    /// The light on the chosen line, and that under the pointer.
    fn shine(&mut self, canvas: &Canvas<'_>, units: Units, focused: bool, seen: f32) {
        let theme = canvas.theme();
        if self.sketch.dots() {
            return;
        }
        self.sketch.fade(seen);
        let first = self.areas[0];
        let chosen = self.beam.at - self.scroll[0];
        let inside = between(chosen, -0.8, 0.0) * between(first.h as f32 - chosen, 0.2, 1.0);
        let pointed =
            self.pointer.and_then(|at| self.areas.iter().find(|area| area.contains(at.x, at.y)));
        let beam = (first, first.y as f32 + chosen, self.beam.bright * inside, theme.accent);
        let breath =
            (*pointed.unwrap_or(&first), self.breath.at, self.breath.bright * 0.3, theme.text);
        for (area, y, light, color) in [(breath.0, breath.1, breath.2, breath.3), beam] {
            if light <= 0.0 || color == theme.accent && !focused {
                continue;
            }
            let across = [area.x, area.right()].map(|x| units.of(x, 0)[0]);
            let foot = (y + 0.92) * units.row;
            self.sketch.shelf(Shelf { across, foot, high: units.row * 0.86 }, color, light);
        }
        self.sketch.fade(1.0);
    }
}

impl PageView {
    /// What can be done with the program, below what it is. An empty row follows, for when there
    /// is more to say.
    fn paint_deeds(&mut self, app: &Pulse, canvas: &mut Canvas<'_>, [x, y]: [i32; 2], lit: f32) {
        let (units, theme) = (canvas.units(), canvas.theme());
        let wide = canvas.width() - MARGIN - x;
        self.deeds = Rect::new(x, y, wide, 2);
        if !app.offers.is_on(On::Page) {
            for (row, [from, to], key) in app.paint_idle(canvas, [x, y], wide, self.pointer, lit) {
                let spot = Rect::new(x + from, y + row, to - from, 1);
                self.spots.push((spot, Act::Press(key)));
            }
            return;
        }
        for (nth, (row, [from, to])) in app.offers.laid().answers().enumerate() {
            self.spots.push((Rect::new(x + from, y + row, to - from, 1), Act::Answer(nth)));
        }
        for row in 0..app.offers.laid().rows.min(2) {
            let top = (y + row as i32) as f32;
            if !self.sketch.dots() {
                let at = [x as f32 * 2.0, top * units.row];
                app.offers.shine(&mut self.sketch, row, at, units, (theme.accent, lit));
            }
            app.offers.paint(canvas, row, [x as f32, top], lit, theme.panel_bg);
        }
    }
}

impl Widget<Pulse> for PageView {
    type Event = Act;

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, captures_mouse: true, ..Flags::default() }
    }

    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        let moves = self.moving || cx.app.offers.is_moving();
        if cx.app.pages.lit() == 1.0 && !moves {
            cx.app.steps(self.pace).wrapping_add(cx.app.offers.stamp() as u64)
        } else {
            cx.app.now.to_bits()
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, Act>) {
        self.pixel = 2.0 / cx.ui.cell_pixels().w.max(1) as f32;
        let seconds = (cx.app.now - self.last).clamp(0.0, 0.25) as f32;
        self.last = cx.app.now;
        let Some(kind) = cx.app.pages.shown() else { return };
        let of = Some((kind, cx.app.who().filter(|_| kind == Kind::About)));
        if self.of != of {
            if self.of.as_ref().map(|(kind, _)| *kind) != Some(kind) {
                (self.chosen, self.tops, self.scroll) = (0, [0; LISTS], [0.0; LISTS]);
                (self.beam, self.breath, self.indent) = (Light::default(), Light::default(), 0.0);
            }
            (self.of, self.fresh) = (of, 0.0);
            (self.from, self.had) = ([None; LISTS], [0; LISTS]);
            self.places.clear();
        }
        // what was painted last is done with by now
        self.moving =
            is_told(cx.app, kind) && go(&mut self.fresh, 1.0, 1.0 - (-seconds * 12.0).exp(), 0.01);
        self.moving |= cx.app.pages.glide(seconds) | cx.app.pages.until.is_moving();
        if cx.app.pages.shown() == Some(Kind::Battery) {
            let parts = takers(&cx.app.live().0.signs);
            self.moving |= cx.app.pages.measure(parts, seconds);
        }
        if kind == Kind::About {
            let room = cx.ui.rect().w - 2 * MARGIN - self.indent.ceil() as i32;
            cx.app.offers.pixel = self.pixel;
            if cx.app.offers.is_on(On::Page) {
                cx.app.offers.lay(room, seconds);
            }
            self.moving |= cx.app.offers.is_moving();
            let over = self.pointer.and_then(|at| self.act_at(at));
            if let Some(Act::Answer(nth)) = over {
                cx.app.offers.point(nth);
            }
        }
        let focused = cx.ui.focused() == Some(cx.app.parts.page.into());
        let chosen = self.rows.get(self.chosen).filter(|_| focused).map(|(row, _)| *row as f32);
        self.moving |= self.beam.follow(chosen, seconds);
        // what can be done with it has a light of its own
        let listed = self.pointer.filter(|at| !self.deeds.contains(at.x, at.y));
        let over = listed.filter(|at| self.spots.iter().any(|(rect, _)| rect.contains(at.x, at.y)));
        self.moving |= self.breath.follow(over.map(|at| at.y as f32), seconds);
        let paged = self.places.iter().any(|(_, place)| place.there < 1.0);
        self.moving |= paged || self.scroll != self.tops.map(|top| top as f32);
    }

    fn key(&mut self, cx: &mut Cx<'_, Pulse, Act>, key: &KeyEvent) -> bool {
        let page = self.areas[0].h.max(2) as isize - 1;
        match key.key {
            Key::Up => self.go(-1),
            Key::Down => self.go(1),
            Key::PageUp => self.go(-page),
            Key::PageDown => self.go(page),
            Key::Home => self.go(isize::MIN / 2),
            Key::End => self.go(isize::MAX / 2),
            Key::Enter => {
                if let Some((_, act)) = self.rows.get(self.chosen) {
                    cx.ui.emit(act.clone());
                }
            }
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, Act>, event: &MouseEvent) -> bool {
        let at = Point::new(event.x - cx.ui.rect().x, event.y - cx.ui.rect().y);
        if self.go_along(cx, event, at) {
            self.pointer = Some(at);
            cx.ui.repaint();
            return true;
        }
        let list = self.areas.iter().position(|area| area.contains(at.x, at.y)).unwrap_or(0);
        match event.kind {
            MouseKind::WheelUp => self.tops[list] = self.tops[list].saturating_sub(3),
            MouseKind::WheelDown => self.tops[list] += 3,
            MouseKind::Motion => {
                if self.pointer.replace(at) != Some(at) {
                    cx.ui.repaint();
                }
                return false;
            }
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Pulse, Act>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn pointer_shape(&self, _cx: &View<'_, Pulse>, at: Point) -> Option<PointerShape> {
        self.act_at(at).map(|_| PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, Pulse, Act>, at: Point) {
        // one that goes along a curve was there as it was pressed
        let act = self.act_at(at).filter(|act| !matches!(act, Act::Travel(_)));
        let Some(act) = act else { return };
        if let Some(row) = self.rows.iter().position(|(_, own)| *own == act) {
            self.chosen = row;
        }
        cx.ui.emit(act);
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let Some(kind) = app.pages.shown() else { return };
        let sheet = Self::sheet(app, kind, canvas);
        let (w, h) = (canvas.width(), canvas.height());
        let (units, wide) = (canvas.units(), w - 2 * MARGIN);
        let lit = app.pages.lit();
        let seconds = (app.now - self.painted).clamp(0.0, 0.25) as f32;
        self.painted = app.now;
        // what it is called is known at once, the rest as it is told
        let seen = lit * if canvas.has_shapes() { self.fresh } else { self.fresh.ceil() };
        self.sketch.begin(canvas);
        self.said.clear();
        self.spots.clear();
        self.fields.clear();
        self.rows.clear();
        self.areas = [Rect::default(); LISTS];
        self.deeds = Rect::default();
        self.pace = (units.of(wide, 0)[0] / SPAN as f32).max(0.05);

        let mut x = MARGIN as f32;
        if let Some((figure, color)) = &sheet.figure {
            self.sketch.fade(lit);
            let high = units.row * 2.5;
            let at = [units.of(MARGIN, 0)[0], units.row * 1.15];
            let long = self.sketch.figures(figure, at, high, (high * 0.045).max(0.5), *color);
            self.sketch.fade(1.0);
            let indent = (long / 2.0).ceil() + GAP as f32;
            let fresh = self.indent == 0.0 || !canvas.has_shapes();
            self.moving |=
                go(&mut self.indent, indent, if fresh { 1.0 } else { part(seconds) }, 0.05);
            x += self.indent;
        }
        let bg = theme.panel_bg;
        self.say([x, 1.0], w - MARGIN, sheet.title, lit, bg);
        for (nth, note) in sheet.notes.into_iter().enumerate() {
            self.say([x, 2.0 + nth as f32], w - MARGIN, note, seen, bg);
        }

        let across = beside(wide) as usize;
        let curves = if sheet.stacked { 1 } else { across };
        let rows = sheet.tiles.len().div_ceil(curves) as i32;
        if std::mem::replace(&mut self.size, (w, h)) != (w, h) {
            (self.from, self.had) = ([None; LISTS], [0; LISTS]);
        }
        for (had, list) in self.had.iter_mut().zip(&sheet.lists) {
            *had = (*had).max(list.lines.len() as i32);
        }
        let had = &self.had[..sheet.lists.len().min(LISTS)];
        let columns = had.len().clamp(1, 2);
        let first = had.iter().take(columns).copied().max().unwrap_or(0);
        let more = |column: usize| {
            let others = had.iter().skip(column + columns).step_by(columns);
            let others = others.filter(|lines| **lines > 0).map(|lines| lines.min(&SOME) + 1);
            had.get(column).copied().unwrap_or(0) + others.sum::<i32>()
        };
        let all = (0..columns).map(more).max().unwrap_or(0);
        let head = if kind == Kind::About { HEAD + 1 } else { HEAD };
        let [shown, each, room] = fit(h - head, rows, [first, all]);
        let stacked = stack(had, columns, room);
        let count = sheet.tiles.len().min(shown as usize * curves);
        let wide_one = sheet.first_wide && across == 3;
        let grid = |count: usize, beside: usize| match grid(count, beside, wide) {
            _ if wide_one && (count, beside) == (2, 3) => {
                let [_, far] = self::grid(3, 3, wide)[1];
                vec![[0, far], [far + GAP, wide]]
            }
            places => places,
        };
        let places = grid(count, curves);
        let area = |(nth, [from, to]): (usize, [i32; 2])| {
            let y = head + (nth / curves) as i32 * (each + 2);
            Rect::new(MARGIN + from, y, to - from, each + 1)
        };
        let areas: Vec<Rect> = places.into_iter().enumerate().map(area).collect();
        // all that go along the same time mark the moment that is pointed at in one of them
        let fields = sheet.tiles.iter().zip(&areas).map(|(tile, area)| {
            let inside = Rect::new(area.x, area.y + 1, area.w, area.h - 1);
            (inside, tile.times, tile.visit)
        });
        self.fields.extend(fields);
        for (tile, area) in sheet.tiles.into_iter().zip(areas) {
            self.paint_tile(app, canvas, tile, area, seen);
        }

        let y = head + shown * (each + 2);
        if std::mem::replace(&mut self.lists, sheet.lists.len()) != sheet.lists.len() {
            self.places.clear();
        }
        // two lists stand below what is beside each other above them
        let places = grid(columns, across.max(columns));
        for (list, (column, from, rows)) in sheet.lists.into_iter().enumerate().zip(stacked) {
            let (nth, [left, right]) = (list.0, places[column]);
            let area = Rect::new(MARGIN + left, y + from, right - left, rows);
            let fresh = self.from[nth].is_none() || !canvas.has_shapes();
            let mut from = self.from[nth].unwrap_or(area.y as f32);
            let part = if fresh { 1.0 } else { part(seconds) };
            self.moving |= go(&mut from, area.y as f32, part, 0.02);
            self.from[nth] = Some(from);
            self.paint_list(canvas, list, (area, from), [seen, seconds]);
        }
        self.shine(canvas, units, cx.focused(), seen);
        if kind == Kind::About {
            self.paint_deeds(app, canvas, [x.ceil() as i32, HEAD - 1], lit);
        }

        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, h), self.sketch.drawn(), still, theme.panel_bg);
        let ground = theme.overlay_ground();
        for Said { at: [x, y], end, bits, seen, bg } in self.said.drain(..) {
            let (mut x, shift) = (x.floor() as i32, x.fract());
            for (text, color, bold) in &bits {
                let ink = TextStyle { fg: color.faded(ground, 1.0 - seen), bg, bold: *bold };
                if end - x < 1 || seen <= 0.0 {
                    break;
                }
                let text = cut(text, end - x);
                put(canvas, [x as f32 + shift, y], &text, ink);
                x += width::of_text(&text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_are_as_high_as_what_is_below_them_allows() {
        let fit = |left, rows, lines| super::fit(left, rows, [lines, lines]);
        assert_eq!(fit(44, 3, 12), [3, 8, 14]);
        assert_eq!(fit(30, 3, 12), [3, 4, 12]);
        // a few lines are cut before a row of curves is left out
        assert_eq!(fit(19, 3, 12), [3, 2, 7]);
        assert_eq!(fit(16, 3, 7), [2, 3, 6]);
        assert_eq!(fit(8, 3, 7), [0, 0, 8], "and without room there are none");
        assert_eq!(fit(9, 1, 1), [1, 6, 1]);
        assert_eq!(fit(-3, 1, 1), [0, 0, 0]);
        // all the lists have room before curves are higher than good, and not before they are good
        assert_eq!(super::fit(48, 2, [9, 26]), [2, 9, 26]);
        assert_eq!(super::fit(24, 1, [9, 26]), [1, 13, 9]);
    }

    #[test]
    fn a_list_stands_below_another_where_there_is_room() {
        let all = [12, 8, 9, 16];
        assert_eq!(stack(&all, 2, 30), [(0, 0, 12), (1, 0, 8), (0, 13, 9), (1, 9, 16)]);
        assert_eq!(stack(&all, 2, 20), [(0, 0, 12), (1, 0, 8), (0, 13, 7), (1, 9, 11)]);
        assert_eq!(stack(&all, 2, 12), [(0, 0, 12), (1, 0, 8), (0, 13, 0), (1, 9, 0)]);
        assert_eq!(stack(&[5, 0, 0, 3], 2, 9), [(0, 0, 5), (1, 0, 0), (0, 6, 0), (1, 0, 3)]);
        assert_eq!(stack(&[40], 1, 9), [(0, 0, 9)]);
    }

    #[test]
    fn the_last_one_takes_what_is_left_of_its_row() {
        assert_eq!(grid(5, 2, 103), [[0, 50], [53, 103], [0, 50], [53, 103], [0, 103]]);
        assert_eq!(grid(5, 3, 126), [[0, 40], [43, 83], [86, 126], [0, 40], [43, 126]]);
        assert_eq!(grid(1, 3, 126), [[0, 126]]);
        assert_eq!([30, 77, 126, 400].map(beside), [1, 2, 3, 3]);
    }
}
