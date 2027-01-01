//! The programs, those that raise the rate most at the top.
//!
//! A row that gets another place glides there, so the eye can follow it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::{Camera, Units};
use qxtui::render::width;
use qxtui::render::{Anchor, TextStyle};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect};

use super::Pulse;
use super::errand::much;
use super::find::{self, Find, Took};
use super::glide::{Light, between, go, part, quick};
use super::head::MARGIN;
use super::ink::{self, heat};
use super::offer::On;
use super::sketch::{At, Shelf, Sketch, within};
use crate::body::{self, LOOK, Load, MOST, Order, REST, TREND};
use crate::words::bytes;

/// The columns right of the names, from the right: the last minute, memory, CPU, beats.
const TRENDS: i32 = 44;
/// Columns that the names can have more than they have in a narrow list.
const MORE: i32 = 10;
const MEMORY: i32 = 9;
const CPU: i32 = 8;
const BEATS: i32 = 8;
/// Seconds for which one sees that a program jumped.
const JUMP: f64 = 2.5;
/// Seconds within which two clicks are one.
pub const DOUBLE: f64 = 0.45;
/// Where the names begin.
pub const NAMES: i32 = 4;
/// Where that begins which is part of the row above it.
const BELOW: i32 = NAMES + 2;
/// Pieces of the line beside what is unfolded, each a little fainter.
const PIECES: u8 = 12;

/// What a row is of: a program, or one process of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    Load(Arc<str>),
    Part(Arc<str>, i32),
}

impl Row {
    pub fn load(&self) -> &Arc<str> {
        match self {
            Self::Load(name) | Self::Part(name, _) => name,
        }
    }

    pub fn process(&self) -> Option<i32> {
        match self {
            Self::Load(_) => None,
            Self::Part(_, pid) => Some(*pid),
        }
    }
}

/// What stands in a row of cells: one of those, or what can be done with the one above it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Item {
    Row(Row),
    Offer(usize),
}

pub enum ListEvent {
    /// End what is chosen.
    End,
    /// What can be done with it is wanted, or that is answered.
    Offer,
    Answer(usize),
    /// More of the chosen one is wanted.
    About,
    Sort(Order),
}

/// How a row is seen: all of it on its way to what it is.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// In rows from the first.
    at: f32,
    /// How much of a new one is there, 0 to 1.
    there: f32,
    beats: f32,
    held: f32,
    /// How far it is unfolded, 0 to 1.
    open: f32,
}

#[derive(Default)]
pub struct ListView {
    marks: Sketch,
    open: HashSet<Arc<str>>,
    chosen: Option<Row>,
    /// The first row shown.
    top: usize,
    /// The row under the pointer, and which one of those on the screen that is.
    hover: Option<Row>,
    /// The row that was clicked last, and when.
    clicked: Option<(Row, f64)>,
    pointer: Option<i32>,
    places: HashMap<Item, Place>,
    /// How many rows there were of what can be done.
    offered: usize,
    /// When a program jumped.
    jumps: HashMap<Arc<str>, f64>,
    last: f64,
    /// Whether something is on its way, and how many units a second the lines move.
    moving: bool,
    pace: f32,
    /// Figures of the rows on the screen are on their way.
    counting: bool,
    /// The light on the chosen row, and that under the pointer.
    beam: Light,
    breath: Light,
    /// The first row shown, on its way to `top`.
    scroll: f32,
    /// What is looked for, while that is asked.
    find: Option<Find>,
}

impl Styled for ListView {}

impl ListView {
    /// Lets one type what to find.
    pub fn find(&mut self) {
        self.find.get_or_insert_default().typing = true;
    }

    /// Shows all again. Answers whether it did not already.
    pub fn show_all(&mut self) -> bool {
        self.find.take().is_some()
    }

    pub fn typing(&self) -> bool {
        self.find.as_ref().is_some_and(|find| find.typing)
    }

    /// What was typed came to something.
    fn took(&mut self, app: &Pulse, took: Took, room: usize) {
        match took {
            Took::Changed => self.top = 0,
            Took::Kept => {}
            Took::Done => {
                if let Some(find) = &mut self.find {
                    find.typing = false;
                }
                let rows = self.rows(app);
                if !self.chosen.as_ref().is_some_and(|chosen| rows.contains(chosen)) {
                    self.chosen = rows.first().cloned();
                }
                self.follow(&self.items(app), room);
            }
        }
    }

    pub fn chosen(&self) -> Option<&Row> {
        self.chosen.as_ref()
    }

    /// Every row there is, in order.
    fn rows(&self, app: &Pulse) -> Vec<Row> {
        let mut rows = Vec::new();
        for load in &app.body.loads {
            if self.find.as_ref().is_some_and(|find| !find.finds(&load.name)) {
                continue;
            }
            rows.push(Row::Load(load.name.clone()));
            if self.open.contains(&load.name) && load.parts.len() > 1 {
                rows.extend(load.parts.iter().map(|part| Row::Part(load.name.clone(), part.pid)));
            }
        }
        rows
    }

    /// The same, and what can be done with the chosen one below it.
    fn items(&self, app: &Pulse) -> Vec<Item> {
        let below = app.offers.below();
        let mut items = Vec::new();
        for row in self.rows(app) {
            let more = below.filter(|(of, _)| **of == row).map_or(0, |(_, rows)| rows);
            items.push(Item::Row(row));
            items.extend((0..more).map(Item::Offer));
        }
        items
    }

    /// Keeps the chosen row in sight, with what hangs below it, and the list full.
    fn follow(&mut self, items: &[Item], room: usize) {
        let is_chosen =
            |item: &Item| matches!(item, Item::Row(row) if Some(row) == self.chosen.as_ref());
        if let Some(at) = items.iter().position(is_chosen) {
            let more = items[at + 1..].iter().take_while(|item| matches!(item, Item::Offer(_)));
            self.top = self.top.clamp((at + 1 + more.count()).saturating_sub(room).min(at), at);
        }
        self.top = self.top.min(items.len().saturating_sub(room));
    }

    /// Goes to a program, and has it in sight.
    pub fn choose(&mut self, app: &Pulse, name: &Arc<str>, room: usize) {
        self.chosen = Some(Row::Load(name.clone()));
        self.follow(&self.items(app), room);
    }

    /// Goes to one process of a program, which unfolds for it.
    pub fn choose_process(&mut self, app: &Pulse, name: &Arc<str>, pid: i32, room: usize) {
        self.open.insert(name.clone());
        self.chosen = Some(Row::Part(name.clone(), pid));
        self.follow(&self.items(app), room);
    }

    fn go(&mut self, app: &Pulse, room: usize, by: isize) {
        let rows = self.rows(app);
        if rows.is_empty() {
            return;
        }
        let at = self.chosen.as_ref().and_then(|c| rows.iter().position(|row| row == c));
        let to = match at {
            Some(at) => at.saturating_add_signed(by).min(rows.len() - 1),
            None if by < 0 => rows.len() - 1,
            None => self.top.min(rows.len() - 1),
        };
        self.chosen = Some(rows[to].clone());
        self.follow(&self.items(app), room);
    }

    /// Opens or shuts the program of the chosen row.
    fn unfold(&mut self, open: Option<bool>) {
        let Some(row) = &self.chosen else { return };
        let name = row.load().clone();
        if open.unwrap_or(!self.open.contains(&name)) {
            self.open.insert(name);
        } else {
            self.open.remove(&name);
            self.chosen = Some(Row::Load(name));
        }
    }

    fn item_at(&self, app: &Pulse, y: i32) -> Option<Item> {
        let at = self.top + usize::try_from(y - 1).ok()?;
        self.items(app).into_iter().nth(at)
    }

    fn row_at(&self, app: &Pulse, y: i32) -> Option<Row> {
        match self.item_at(app, y)? {
            Item::Row(row) => Some(row),
            Item::Offer(_) => None,
        }
    }

    /// The answer at a place, if what can be done stands there.
    fn answer_at(&self, app: &Pulse, at: Point) -> Option<usize> {
        let Some(Item::Offer(row)) = self.item_at(app, at.y) else { return None };
        app.offers.laid().answer(Point::new(at.x - BELOW, row as i32))
    }

    /// Where the columns begin or end, by the width there is.
    fn columns(w: i32) -> Columns {
        // what a wider one has more is for the names first
        let names = ((w - 60) / 2).clamp(0, MORE);
        let trends = (w - 50 - names).clamp(0, TRENDS);
        let trends = if trends < 8 { 0 } else { trends };
        let end = w - MARGIN - trends;
        let memory = end;
        let cpu = memory - MEMORY;
        let beats = cpu - CPU;
        Columns { trends: Rect::new(end + 3, 0, (trends - 3).max(0), 1), memory, cpu, beats }
    }

    fn paint_head(&mut self, app: &Pulse, canvas: &mut Canvas<'_>, columns: Columns) {
        let theme = canvas.theme();
        let ink = |order| TextStyle {
            fg: if app.body.order() == order { theme.accent } else { theme.dim },
            bold: app.body.order() == order,
            ..TextStyle::default()
        };
        if let Some(find) = &mut self.find {
            let found = app.body.loads.iter().filter(|load| find.finds(&load.name)).count();
            find.paint(app, canvas, columns.names(), [found, app.body.loads.len()]);
        } else {
            canvas.text(NAMES, 0, "program", ink(Order::Name));
        }
        right(canvas, columns.beats, 0.0, "beats", ink(Order::Beats));
        right(canvas, columns.cpu, 0.0, "CPU", ink(Order::Beats));
        right(canvas, columns.memory, 0.0, "memory", ink(Order::Memory));
        if columns.trends.w > 0 {
            let dim = TextStyle { fg: theme.dim, ..TextStyle::default() };
            let head = if columns.trends.w >= 12 { "last minute" } else { "minute" };
            right(canvas, columns.trends.right(), 0.0, head, dim);
        }
    }
}

#[derive(Clone, Copy)]
struct Columns {
    trends: Rect,
    /// The columns the numbers end before.
    memory: i32,
    cpu: i32,
    beats: i32,
}

impl Columns {
    /// The column the names end before.
    fn names(&self) -> i32 {
        self.beats - BEATS
    }
}

/// A text at a row that may be on its way between two.
fn put(canvas: &mut Canvas<'_>, x: i32, y: f32, text: &str, style: TextStyle) {
    if (y - y.round()).abs() < 0.02 {
        canvas.text(x, y.round() as i32, text, style);
    } else {
        canvas.free_text([x as f32, y], text, style, Anchor::Start);
    }
}

fn right(canvas: &mut Canvas<'_>, end: i32, y: f32, text: &str, style: TextStyle) {
    put(canvas, end - width::of_text(text), y, text, style);
}

/// How much is seen of each row, by where it is: two that change places do not run through each
/// other's letters. The one that is to be higher is seen, the other one makes way.
pub fn clear(at: &[f32], whole: bool) -> Vec<f32> {
    let seen = |(nth, y): (usize, &f32)| {
        let off = at[..nth].iter().map(|other| (other - y).abs()).fold(1.0, f32::min);
        // there is one in each row of cells, also where it is drawn between two of them: the
        // letters of the other one would stand in its name
        let alone = at[..nth].iter().all(|other| other.round() != y.round());
        f32::from(alone) * if whole { ((off - 0.5) / 0.4).clamp(0.0, 1.0) } else { 1.0 }
    };
    at.iter().enumerate().map(seen).collect()
}

impl ListView {
    fn paint_figures(
        canvas: &mut Canvas<'_>,
        columns: Columns,
        y: f32,
        of: &Place,
        ink: impl Fn(Color, f32, bool) -> TextStyle,
    ) {
        let theme = canvas.theme();
        let glides = canvas.has_shapes();
        // a dot stands for nothing: it goes before a figure comes, and the other way round
        let mut say = |end: i32, much: f32, told: String, color: Color, bold: bool| {
            let seen = if glides { between(much, 0.2, 1.0) * 2.0 - 1.0 } else { much - 0.5 };
            match seen {
                0.0.. => {
                    right(canvas, end, y, &told, ink(color, if glides { seen } else { 1.0 }, bold))
                }
                _ => right(
                    canvas,
                    end,
                    y,
                    "·",
                    ink(theme.dim, if glides { -seen } else { 1.0 }, false),
                ),
            }
        };
        let beats = of.beats;
        let told =
            if beats >= 9.95 { format!("+{beats:.0}") } else { format!("+{:.1}", beats.max(0.1)) };
        say(columns.beats, beats / 0.1, told, heat(theme, REST + beats * 2.2), beats >= 9.95);
        let cpu = beats / body::beats(1.0) * 100.0;
        say(columns.cpu, cpu / 0.1, format!("{:.1}%", cpu.max(0.1)), theme.dim, false);
        // what holds little steps back
        let much = between(of.held / (1 << 30) as f32, 0.02, 1.0);
        let color = theme.dim.mix(ink::memory(theme), 0.25 + 0.75 * much);
        say(columns.memory, of.held / 2.0, bytes(of.held as u64), color, false);
    }

    /// Has all that is seen go on towards what is.
    fn glide(&mut self, app: &Pulse, seconds: f32) {
        let items = self.items(app);
        let loads: HashMap<&str, &Load> = app.body.loads.iter().map(|l| (&*l.name, l)).collect();
        let (quick, slow) = (quick(seconds), part(seconds));
        let shown = self.top..self.top + 200;
        (self.moving, self.counting) = (false, false);
        let mut before = std::mem::take(&mut self.places);
        for (nth, item) in items.iter().enumerate() {
            let Item::Row(row) = item else {
                let fresh = Place { at: nth as f32, there: 1.0, ..Place::default() };
                let mut place = before.remove(item).unwrap_or(fresh);
                self.moving |= go(&mut place.at, nth as f32, slow.max(quick * 0.6), 0.03);
                self.places.insert(item.clone(), place);
                continue;
            };
            let Some(load) = loads.get(&**row.load()) else { continue };
            let (beats, held) = match row {
                Row::Load(_) => (load.beats(), load.held.all()),
                Row::Part(_, pid) => {
                    let part = load.parts.iter().find(|part| part.pid == *pid);
                    part.map_or((0.0, 0), |part| (body::beats(part.share), part.held.all()))
                }
            };
            // a new one is where it belongs from the start, and comes up there
            let (to, held) = (nth as f32, held as f32);
            let mut place =
                before.remove(item).unwrap_or(Place { at: to, beats, held, ..Place::default() });
            self.moving |= go(&mut place.at, to, slow.max(quick * 0.6), 0.03);
            self.moving |= go(&mut place.there, 1.0, slow, 0.01);
            let open = matches!(row, Row::Load(name) if self.open.contains(name));
            self.moving |= go(&mut place.open, f32::from(open), slow.max(quick * 0.6), 0.01);
            let counts = go(&mut place.beats, beats, slow, 0.02)
                | go(&mut place.held, held, slow, held * 2e-3);
            self.counting |= counts && shown.contains(&nth);
            self.places.insert(item.clone(), place);
        }

        self.hover = self.pointer.and_then(|y| self.row_at(app, y));
        let at =
            |row: &Option<Row>| self.places.get(&Item::Row(row.clone()?)).map(|place| place.at);
        let (chosen, hover) = (at(&self.chosen), at(&self.hover));
        self.moving |= self.beam.follow(chosen, seconds);
        self.moving |= self.breath.follow(hover.filter(|_| self.hover != self.chosen), seconds);
        self.moving |= go(&mut self.scroll, self.top as f32, quick, 0.01);
    }

    /// The light a row stands in: the accent at the chosen one, a breath where the pointer is.
    fn shine(&mut self, canvas: &Canvas<'_>, end: i32, focused: bool) {
        let (units, theme) = (canvas.units(), canvas.theme());
        let across = [MARGIN, end].map(|x| units.of(x, 0)[0]);
        let beam = (self.beam, theme.accent, if focused { 1.0 } else { 0.6 });
        for (light, color, bright) in [(self.breath, theme.text, 0.3), beam] {
            let y = light.at - self.scroll + 1.0;
            // it goes out as it leaves the list
            let bright = bright * light.bright * y.clamp(0.0, 1.0);
            if bright > 0.0 {
                let shelf = Shelf { across, foot: (y + 0.92) * units.row, high: units.row * 0.86 };
                self.marks.shelf(shelf, color, bright);
            }
        }
    }

    /// What a row with several processes opens by: a fine hook that turns as it does. That there are
    /// some its number says, so it is only there when one is at it.
    fn draw_hook(&mut self, units: Units, y: f32, open: f32, color: Color, seen: f32) {
        let middle = [(MARGIN * 2 + 1) as f32, (y + 0.52) * units.row];
        let (sin, cos) = (open * std::f32::consts::FRAC_PI_2).sin_cos();
        let turned = |[x, y]: At| [middle[0] + x * cos - y * sin, middle[1] + x * sin + y * cos];
        let [from, tip, to] = [[-0.3, -0.8], [0.5, 0.0], [-0.3, 0.8]].map(turned);
        self.marks.stroke(from, tip, 0.34, color, seen);
        self.marks.stroke(tip, to, 0.34, color, seen);
    }

    /// The line from there down to the last of its processes, which goes out on its way.
    fn draw_branch(&mut self, units: Units, [from, to]: [f32; 2], color: Color, seen: f32) {
        let x = (MARGIN * 2 + 1) as f32;
        let [from, to] = [from, to].map(|y| y * units.row);
        let light = |part: f32| seen * (0.7 - 0.55 * part);
        let mut last = [x, from];
        for piece in 1..=PIECES {
            let part = f32::from(piece) / f32::from(PIECES);
            let next = [x, from + (to - from) * part];
            self.marks.stroke(last, next, 0.22, color, light(part));
            last = next;
        }
    }

    /// The line of the last minute.
    fn draw(
        &mut self,
        app: &Pulse,
        canvas: &Canvas<'_>,
        load: &Load,
        (y, clear): (f32, f32),
        columns: Columns,
    ) {
        let (row, theme) = (canvas.units().row, canvas.theme());
        if columns.trends.w == 0 {
            return;
        }
        let (left, wide) = (columns.trends.x as f32 * 2.0, columns.trends.w as f32 * 2.0);
        // at least a tenth of the way to the most, so that a quiet program is a quiet line
        let most = load.trend.iter().copied().fold(13.0, f32::max);
        let step = wide / (TREND - 2) as f32;
        self.pace = step / LOOK as f32;
        // it glides on between one look and the next
        let end = left + wide + (1.0 - app.since_look()) * step;
        let (foot, high) = ((y + 0.92) * row, row * 0.8);
        let mut last: Option<([f32; 2], f32)> = None;
        for (back, &value) in load.trend.iter().rev().enumerate() {
            let x = end - back as f32 * step;
            let to = [x, foot - value / most * high];
            if let Some((from, newer)) = last.replace((to, value))
                && let Some([to, from]) = within(to, from, [left, left + wide])
            {
                let lit = 1.0 - back as f32 / TREND as f32 * 0.7;
                // one that is nearly at rest is no row of dashes, bright here and dark there
                let does = value.max(newer).max(load.beats()) / 0.15;
                let lit = lit * (0.25 + 0.7 * does.min(1.0));
                self.marks.stroke(from, to, 0.45, heat(theme, REST + value * 2.2), lit * clear);
            }
        }
    }
}

impl Widget<Pulse> for ListView {
    type Event = ListEvent;

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, takes_right_button: true, ..Flags::default() }
    }

    /// Each frame while something glides or is lit, less often while figures do nothing but count,
    /// else as often as the lines move.
    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        match () {
            () if self.moving || self.typing() || cx.app.offers.is_moving() => cx.app.now.to_bits(),
            // nobody reads more of them
            () if self.counting => (cx.app.now * 30.0) as u64,
            () => cx.app.steps(self.pace).wrapping_add(cx.app.offers.stamp() as u64),
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>) {
        if cx.app.then().is_some()
            && let Some(Row::Part(name, _)) = &self.chosen
        {
            // the past knows no processes one could name
            self.chosen = Some(Row::Load(name.clone()));
        }
        let chosen = self.chosen.as_ref().map(Row::load);
        let process = self.chosen.as_ref().and_then(Row::process);
        if chosen != cx.app.chosen.as_ref() || process != cx.app.process {
            (cx.app.chosen, cx.app.process) = (chosen.cloned(), process);
            cx.app.ask();
        }
        cx.app.typing = self.typing();
        let now = cx.app.now;
        let seconds = (now - self.last).clamp(0.0, 0.25) as f32;
        self.last = now;
        if cx.app.offers.is_on(On::Row) {
            cx.app.offers.pixel = 2.0 / cx.ui.cell_pixels().w.max(1) as f32;
            cx.app.offers.lay(cx.ui.rect().w - BELOW - MARGIN, seconds);
        }
        let offered = cx.app.offers.below().map_or(0, |(_, rows)| rows);
        if std::mem::replace(&mut self.offered, offered) < offered {
            self.follow(&self.items(cx.app), (cx.ui.rect().h - 1).max(1) as usize);
        }
        self.glide(cx.app, seconds);
        for load in cx.app.body.loads.iter().filter(|load| load.jumped) {
            self.jumps.entry(load.name.clone()).or_insert(now);
        }
        self.jumps.retain(|_, at| now - *at < JUMP);
        self.moving |= !self.jumps.is_empty();
    }

    fn key(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, key: &KeyEvent) -> bool {
        let room = (cx.ui.rect().h - 1).max(1) as usize;
        let page = room as isize - 1;
        if let Some(find) = self.find.as_mut().filter(|find| find.typing) {
            let took = find.key(cx, key, find::room(Self::columns(cx.ui.rect().w).names()));
            self.took(cx.app, took, room);
            cx.ui.repaint();
            // what goes up or down goes on from what was found
            if took != Took::Done || !matches!(key.key, Key::Up | Key::PageUp | Key::PageDown) {
                return true;
            }
        }
        match key.key {
            Key::Up => self.go(cx.app, room, -1),
            Key::Down => self.go(cx.app, room, 1),
            Key::PageUp => self.go(cx.app, room, -page),
            Key::PageDown => self.go(cx.app, room, page),
            Key::Home => self.go(cx.app, room, isize::MIN / 2),
            Key::End => self.go(cx.app, room, isize::MAX / 2),
            Key::Right => self.unfold(Some(true)),
            Key::Left => self.unfold(Some(false)),
            Key::Enter => self.unfold(None),
            Key::Delete if self.chosen.is_some() => cx.ui.emit(ListEvent::End),
            Key::Escape if self.chosen.is_some() => self.chosen = None,
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn paste(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, text: &str) -> bool {
        let Some(find) = self.find.as_mut().filter(|find| find.typing) else { return false };
        let took = find.paste(text);
        self.took(cx.app, took, 0);
        cx.ui.repaint();
        true
    }

    fn pointer_shape(&self, cx: &View<'_, Pulse>, at: Point) -> Option<PointerShape> {
        let names = NAMES..Self::columns(cx.rect().w).names();
        if self.answer_at(cx.app, at).is_some() {
            return Some(PointerShape::Hand);
        }
        let typed = self.find.is_some() && at.y == 0 && names.contains(&at.x);
        typed.then_some(PointerShape::Text)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, event: &MouseEvent) -> bool {
        let rows = self.items(cx.app).len();
        let room = (cx.ui.rect().h - 1).max(1) as usize;
        match event.kind {
            MouseKind::WheelUp => self.top = self.top.saturating_sub(3),
            MouseKind::WheelDown => self.top = (self.top + 3).min(rows.saturating_sub(room)),
            MouseKind::Press if event.button == 2 => {
                let Some(row) = self.row_at(cx.app, event.y - cx.ui.rect().y) else { return false };
                self.chosen = Some(row);
                cx.ui.emit(ListEvent::Offer);
            }
            MouseKind::Motion => {
                let pointer = Some(event.y - cx.ui.rect().y);
                let at = Point::new(event.x - cx.ui.rect().x, event.y - cx.ui.rect().y);
                if let Some(nth) = self.answer_at(cx.app, at) {
                    cx.app.offers.point(nth);
                }
                if std::mem::replace(&mut self.pointer, pointer) != pointer {
                    cx.ui.repaint();
                }
                return false;
            }
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn click(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, at: Point) {
        let columns = Self::columns(cx.ui.rect().w);
        if let Some(find) = self.find.as_mut().filter(|_| at.y == 0 && at.x < columns.names()) {
            find.press(at.x - NAMES, find::room(columns.names()));
        } else if at.y == 0 {
            let order = match at.x {
                x if x < columns.names() => Order::Name,
                x if x < columns.cpu => Order::Beats,
                _ => Order::Memory,
            };
            cx.ui.emit(ListEvent::Sort(order));
        } else if let Some(nth) = self.answer_at(cx.app, at) {
            cx.ui.emit(ListEvent::Answer(nth));
        } else if let Some(row) = self.row_at(cx.app, at.y) {
            // the order may change between two clicks: both are to be on the same one
            let before = self.clicked.replace((row.clone(), cx.app.now));
            let again = before.is_some_and(|(of, then)| of == row && cx.app.now - then < DOUBLE);
            self.chosen = Some(row);
            if at.x < NAMES {
                self.unfold(None);
            } else if again {
                self.clicked = None;
                cx.ui.emit(ListEvent::About);
            }
        }
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let columns = Self::columns(w);
        self.paint_head(app, canvas, columns);
        let room = (h - 1).max(0) as usize;
        let items = self.items(app);
        if items.is_empty() && self.find.as_ref().is_some_and(|find| !find.is_empty()) {
            let ink = TextStyle { fg: theme.dim, ..TextStyle::default() };
            canvas.text(NAMES, 2, &cut("No program is called that", w - NAMES), ink);
        }
        self.top = self.top.min(items.len().saturating_sub(room));
        self.marks.begin(canvas);
        let mut canvas = canvas.clipped(Rect::new(0, 1, w, h - 1));
        let canvas = &mut canvas;
        let loads: HashMap<&str, &Load> = app.body.loads.iter().map(|l| (&*l.name, l)).collect();

        let glides = canvas.has_shapes();
        if !glides {
            // rows of cells can only stand in rows
            self.scroll = self.top as f32;
        }
        let mut lines = Vec::new();
        // what can be done stands between the others, and is none of them
        let mut offered = Vec::new();
        for (at, item) in items.iter().enumerate() {
            let fresh = Place { at: at as f32, there: 1.0, ..Place::default() };
            let place = self.places.get(item).copied().unwrap_or(fresh);
            let y = place.at - self.scroll + 1.0;
            if y <= 0.0 || y >= h as f32 {
                continue;
            }
            let row = match item {
                Item::Row(row) => row,
                Item::Offer(nth) => {
                    offered.push((*nth, y));
                    continue;
                }
            };
            let Some(load) = loads.get(&**row.load()) else { continue };
            let on = |own: &Option<Row>, light: Light| match glides {
                true => light.on(place.at),
                false => f32::from(own.as_ref() == Some(row)),
            };
            let lit = [on(&self.chosen, self.beam), on(&self.hover, self.breath)];
            let mut bg = theme.panel_bg;
            if !glides && lit != [0.0; 2] {
                let ground = theme.overlay_ground();
                bg = if lit[0] > 0.0 { ground.lifted(14) } else { ground };
                canvas.fill_rect(Rect::new(0, y.round() as i32, w, 1), bg);
            }
            lines.push((y, row, *load, place, lit, bg));
        }
        if glides {
            self.shine(canvas, columns.trends.x, cx.focused());
        }
        // it is read, so the others make way for it
        let at = offered.iter().map(|(_, y)| *y).chain(lines.iter().map(|line| line.0));
        let mut clear = clear(&at.collect::<Vec<f32>>(), glides).split_off(offered.len());
        if glides {
            let bright = if cx.focused() { 1.0 } else { 0.6 };
            for (nth, y) in &offered {
                let at = [BELOW as f32 * 2.0, y * canvas.units().row];
                let ink = (theme.accent, bright * between(*y, 0.2, 1.0));
                app.offers.shine(&mut self.marks, *nth, at, canvas.units(), ink);
            }
        }
        for (clear, (y, _, _, place, ..)) in clear.iter_mut().zip(&lines).filter(|_| glides) {
            // it goes out under the head, and a new one comes up
            *clear *= place.there * between(*y, 0.2, 1.0);
        }
        for ((y, row, load, ..), &clear) in lines.iter().zip(&clear) {
            if matches!(row, Row::Load(_)) && clear > 0.0 {
                self.draw(app, canvas, load, (*y, clear), columns);
            }
        }
        for ((y, row, load, place, [chosen, hover], _), &clear) in lines.iter().zip(&clear) {
            let Row::Load(_) = row else { continue };
            let seen = clear * place.open.max(*chosen).max(*hover);
            if !glides || load.parts.len() < 2 || seen <= 0.0 {
                continue;
            }
            let color = theme.dim.mix(theme.text, 0.5).mix(theme.accent, *chosen);
            self.draw_hook(canvas.units(), *y, place.open, color, seen);
        }
        // also of one that is above what is seen
        let open = lines.iter().enumerate().filter_map(|(nth, (y, row, ..))| match row {
            Row::Part(name, _) => Some((name, *y, clear[nth])),
            Row::Load(_) => None,
        });
        let mut branches: Vec<(&Arc<str>, f32, f32)> = Vec::new();
        for (name, y, seen) in open {
            match branches.iter_mut().find(|(of, ..)| *of == name) {
                Some(branch) => (branch.1, branch.2) = (branch.1.max(y), branch.2.max(seen)),
                None => branches.push((name, y, seen)),
            }
        }
        for (name, last, seen) in branches.into_iter().filter(|_| glides) {
            let above =
                lines.iter().find(|(_, row, ..)| matches!(row, Row::Load(of) if of == name));
            let from = above.map_or(1.0, |(y, ..)| y + 0.98);
            if last + 0.5 > from {
                self.draw_branch(canvas.units(), [from, last + 0.5], theme.dim, seen);
            }
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let marks = self.marks.drawn();
        canvas.drawing(Rect::new(0, 0, w, h), marks, still, theme.panel_bg);

        for (nth, y) in offered {
            let seen = if glides { between(y, 0.2, 1.0) } else { 1.0 };
            app.offers.paint(canvas, nth, [BELOW as f32, y], seen, theme.panel_bg);
        }
        let ground = theme.overlay_ground();
        for ((y, row, load, place, [chosen, hover], bg), clear) in lines.into_iter().zip(clear) {
            if clear <= 0.0 {
                continue;
            }
            let figure = |fg: Color, seen: f32, bold| TextStyle {
                fg: fg.faded(ground, 1.0 - clear * seen),
                bg,
                bold,
            };
            let ink = |fg: Color, bold| figure(fg, 1.0, bold);
            let name_end = columns.names();
            // one that does something, or is pointed at, steps forward
            let awake = between(place.beats, 0.02, 0.12).max(hover);
            let fg = theme.dim.mix(theme.text, awake).mix(theme.accent, chosen);
            match row {
                Row::Load(name) => {
                    let jump = self.jumps.get(name).map_or(0.0, |at| jumped(app.now - at));
                    let fg = fg.faded(heat(theme, MOST), jump);
                    let open = self.open.contains(name);
                    if !glides && load.parts.len() > 1 && (open || chosen.max(hover) > 0.0) {
                        let fg = theme.dim.mix(theme.accent, chosen * 0.6);
                        put(canvas, MARGIN, y, if open { "▾" } else { "▸" }, ink(fg, false));
                    }
                    let mut count =
                        if load.count > 1 { format!(" ×{}", load.count) } else { String::new() };
                    if load.is_paused() {
                        count += "  stands still";
                    } else if let Some(limit) = load.limit() {
                        count += &format!("  up to {}", much(limit));
                    }
                    let most = (name_end - 4 - width::of_text(&count)).max(4);
                    let shown = cut(name, most);
                    // what is looked for stands out from the rest of the name
                    let looked = self.find.as_ref().filter(|find| !find.is_empty());
                    let parts = looked.map_or(["", &shown, ""], |find| find.parts(&shown));
                    let bold = place.beats >= 9.95;
                    let mut x = NAMES;
                    for (nth, part) in parts.into_iter().enumerate() {
                        let fg = match (nth, looked) {
                            (1, Some(_)) => theme.text.mix(theme.accent, chosen),
                            (1, None) => fg,
                            _ => fg.mix(theme.dim, 0.7 - 0.4 * chosen),
                        };
                        put(canvas, x, y, part, ink(fg, bold));
                        x += width::of_text(part);
                    }
                    put(canvas, x, y, &count, ink(theme.dim, false));
                }
                Row::Part(_, pid) => {
                    let Some(part) = load.parts.iter().find(|part| part.pid == *pid) else {
                        continue;
                    };
                    let threads = match part.threads {
                        1 => "1 thread".to_owned(),
                        n => format!("{n} threads"),
                    };
                    if !glides {
                        let last = load.parts.last().is_some_and(|last| last.pid == *pid);
                        put(canvas, 4, y, if last { "╰ " } else { "│ " }, ink(theme.faint, false));
                    }
                    let line = if part.paused { "stands still".to_owned() } else { threads };
                    let line = format!("{pid}  {line}");
                    put(canvas, BELOW, y, &cut(&line, (name_end - BELOW).max(4)), ink(fg, false));
                }
            }
            Self::paint_figures(canvas, columns, y, &place, figure);
        }
    }
}

/// How much of a program's colour is that of a jump, so many seconds after it: it comes quickly
/// and goes slowly.
fn jumped(since: f64) -> f32 {
    between(since as f32, 0.0, 0.25) * (1.0 - (since / JUMP) as f32).clamp(0.0, 1.0)
}

/// The text in at most `columns`, with "…" where it was longer.
pub fn cut(text: &str, columns: i32) -> String {
    if width::of_text(text) <= columns {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        if width::of_text(&out) + 2 > columns {
            break;
        }
        out.push(ch);
    }
    out + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_two_rows_that_pass_each_other_the_higher_one_is_seen() {
        assert_eq!(clear(&[1.0, 2.0, 3.0], true), [1.0; 3]);
        // the first comes up from below the other two
        let [up, next, last] = clear(&[2.4, 2.0, 3.0], true)[..] else { panic!() };
        assert!(up == 1.0 && next == 0.0 && (0.1..0.5).contains(&last), "{next} {last}");
        // in a terminal of cells only one of them is in a row
        assert_eq!(clear(&[2.4, 2.0, 3.0], false), [1.0, 0.0, 1.0]);
    }
}
