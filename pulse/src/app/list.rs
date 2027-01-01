//! The programs, those that raise the rate most at the top.
//!
//! A row that gets another place glides there, so the eye can follow it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::width;
use qxtui::render::{Anchor, TextStyle};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::{Color, Point, Rect};

use super::Pulse;
use super::head::MARGIN;
use super::ink::{bytes, heat};
use super::sketch::{Sketch, within};
use crate::body::{LOOK, Load, MOST, Order, REST, TREND};

/// The columns right of the names, from the right: the last minute, memory, CPU, beats.
const TRENDS: i32 = 44;
const MEMORY: i32 = 9;
const CPU: i32 = 8;
const BEATS: i32 = 8;

/// What a row is of: a program, or one process of it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    Load(Arc<str>),
    Part(Arc<str>, i32),
}

impl Row {
    fn load(&self) -> &Arc<str> {
        match self {
            Self::Load(name) | Self::Part(name, _) => name,
        }
    }
}

pub enum ListEvent {
    /// End this.
    End(Row),
    Sort(Order),
}

#[derive(Default)]
pub struct ListView {
    marks: Sketch,
    open: HashSet<Arc<str>>,
    chosen: Option<Row>,
    /// The first row shown.
    top: usize,
    hover: Option<Row>,
    /// Where rows are on their way to their places, in rows from the first.
    places: HashMap<Row, f32>,
    /// When a program jumped.
    jumps: HashMap<Arc<str>, f64>,
    last: f64,
    /// Whether a row is on its way or lit up, and how many units a second the lines move.
    moving: bool,
    pace: f32,
    /// Where the light on the chosen row is, in rows from the first.
    beam: Option<f32>,
    filter: String,
}

impl Styled for ListView {}

impl ListView {
    pub fn set_filter(&mut self, text: &str) {
        self.filter = text.to_lowercase();
        self.top = 0;
    }

    pub fn chosen(&self) -> Option<&Row> {
        self.chosen.as_ref()
    }

    /// Every row there is, in order.
    fn rows(&self, app: &Pulse) -> Vec<Row> {
        let mut rows = Vec::new();
        for load in &app.body.loads {
            if !load.name.to_lowercase().contains(&self.filter) {
                continue;
            }
            rows.push(Row::Load(load.name.clone()));
            if self.open.contains(&load.name) && load.parts.len() > 1 {
                rows.extend(load.parts.iter().map(|part| Row::Part(load.name.clone(), part.pid)));
            }
        }
        rows
    }

    /// Keeps the chosen row in sight, and the list full.
    fn follow(&mut self, rows: &[Row], room: usize) {
        if let Some(at) = self.chosen.as_ref().and_then(|c| rows.iter().position(|row| row == c)) {
            self.top = self.top.clamp((at + 1).saturating_sub(room), at);
        }
        self.top = self.top.min(rows.len().saturating_sub(room));
    }

    /// Goes to a program, and has it in sight.
    pub fn choose(&mut self, app: &Pulse, name: &Arc<str>, room: usize) {
        self.chosen = Some(Row::Load(name.clone()));
        self.follow(&self.rows(app), room);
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
        self.follow(&rows, room);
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

    fn row_at(&self, app: &Pulse, y: i32) -> Option<Row> {
        let at = self.top + usize::try_from(y - 1).ok()?;
        self.rows(app).into_iter().nth(at)
    }

    /// Where the columns begin or end, by the width there is.
    fn columns(w: i32) -> Columns {
        let trends = (w - 50).clamp(0, TRENDS);
        let trends = if trends < 8 { 0 } else { trends };
        let end = w - MARGIN - trends;
        let memory = end;
        let cpu = memory - MEMORY;
        let beats = cpu - CPU;
        Columns { trends: Rect::new(end + 3, 0, (trends - 3).max(0), 1), memory, cpu, beats }
    }

    fn paint_head(app: &Pulse, canvas: &mut Canvas<'_>, columns: Columns) {
        let theme = canvas.theme();
        let ink = |order| TextStyle {
            fg: if app.body.order() == order { theme.accent } else { theme.dim },
            bold: app.body.order() == order,
            ..TextStyle::default()
        };
        canvas.text(4, 0, "program", ink(Order::Name));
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
fn clear(at: &[f32], whole: bool) -> Vec<f32> {
    let seen = |(nth, y): (usize, &f32)| {
        let off = at[..nth].iter().map(|other| (other - y).abs()).fold(1.0, f32::min);
        match whole {
            true => ((off - 0.35) / 0.5).clamp(0.0, 1.0),
            // where a row is a row of cells there is one in each
            false => f32::from(at[..nth].iter().all(|other| other.round() != y.round())),
        }
    };
    at.iter().enumerate().map(seen).collect()
}

/// What the numbers of a row say.
struct Figures {
    share: f32,
    held: u64,
}

impl ListView {
    fn paint_figures(
        canvas: &mut Canvas<'_>,
        columns: Columns,
        y: f32,
        of: Figures,
        ink: impl Fn(Color, bool) -> TextStyle,
    ) {
        let theme = canvas.theme();
        let beats = crate::body::beats(of.share);
        let (told, color) = match beats {
            b if b >= 9.95 => (format!("+{b:.0}"), heat(theme, REST + b * 2.2)),
            b if b >= 0.05 => (format!("+{b:.1}"), heat(theme, REST + b * 2.2)),
            _ => ("·".to_owned(), theme.dim),
        };
        right(canvas, columns.beats, y, &told, ink(color, beats >= 9.95));
        let cpu = of.share * 100.0;
        let told = if cpu >= 0.05 { format!("{cpu:.1}%") } else { "·".to_owned() };
        right(canvas, columns.cpu, y, &told, ink(theme.dim, false));
        let told = if of.held > 0 { bytes(of.held) } else { "·".to_owned() };
        let color = if of.held >= 1 << 30 { theme.text } else { theme.dim };
        right(canvas, columns.memory, y, &told, ink(color, false));
    }

    /// The light on a row: the accent on the chosen one, a breath of it where the pointer is.
    fn shine(&mut self, canvas: &Canvas<'_>, y: f32, current: bool, focused: bool) {
        let (units, theme) = (canvas.units(), canvas.theme());
        let across = [1.0, units.of(canvas.width() - MARGIN, 0)[0]];
        let middle = (y + 0.5) * units.row;
        let (color, light) = match (current, focused) {
            (true, true) => (theme.accent, 0.34),
            (true, false) => (theme.accent, 0.20),
            (false, _) => (theme.text, 0.10),
        };
        self.marks.beam(across, middle, units.row * 0.90, color, light);
        if current {
            let half = units.row * 0.28;
            self.marks.line([1.6, middle - half], [1.6, middle + half], 0.7, theme.accent, 1.0);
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
                self.marks.stroke(to, from, 0.45, heat(theme, REST + value * 2.2), lit * clear);
            }
        }
    }
}

impl Widget<Pulse> for ListView {
    type Event = ListEvent;

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    /// Each frame while a row glides or lights up, else as often as the lines move.
    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        if self.moving { cx.app.now.to_bits() } else { cx.app.steps(self.pace) }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>) {
        if cx.app.then().is_some()
            && let Some(Row::Part(name, _)) = &self.chosen
        {
            // the past knows no processes one could name
            self.chosen = Some(Row::Load(name.clone()));
        }
        let chosen = self.chosen.as_ref().map(Row::load);
        if chosen != cx.app.chosen.as_ref() {
            cx.app.chosen = chosen.cloned();
        }
        let now = cx.app.now;
        let part = 1.0 - (-(now - self.last).max(0.0) as f32 * 11.0).exp();
        self.last = now;
        let rows = self.rows(cx.app);
        let mut places = HashMap::with_capacity(rows.len());
        for (at, row) in rows.into_iter().enumerate() {
            let to = at as f32;
            // a new one is where it belongs from the start
            let was = self.places.get(&row).copied().unwrap_or(to);
            let next = was + (to - was) * part;
            places.insert(row, if (to - next).abs() < 0.03 { to } else { next });
        }
        self.places = places;
        self.moving = self.places.values().any(|place| place.fract() != 0.0);
        // the light goes from row to row as the eye does
        let to = self.chosen.as_ref().and_then(|row| self.places.get(row)).copied();
        self.beam = to.map(|to| {
            let was = self.beam.unwrap_or(to);
            let next = was + (to - was) * (1.0 - (1.0 - part).powi(2));
            if (to - next).abs() < 0.03 { to } else { next }
        });
        self.moving |= self.beam != to;
        for load in cx.app.body.loads.iter().filter(|load| load.jumped) {
            self.jumps.entry(load.name.clone()).or_insert(now);
        }
        self.jumps.retain(|_, at| now - *at < 2.5);
        self.moving |= !self.jumps.is_empty();
    }

    fn key(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, key: &KeyEvent) -> bool {
        let room = (cx.ui.rect().h - 1).max(1) as usize;
        let page = room as isize - 1;
        match key.key {
            Key::Up => self.go(cx.app, room, -1),
            Key::Down => self.go(cx.app, room, 1),
            Key::PageUp => self.go(cx.app, room, -page),
            Key::PageDown => self.go(cx.app, room, page),
            Key::Home => self.go(cx.app, room, isize::MIN / 2),
            Key::End => self.go(cx.app, room, isize::MAX / 2),
            Key::Right => self.unfold(Some(true)),
            Key::Left => self.unfold(Some(false)),
            Key::Enter | Key::Space => self.unfold(None),
            Key::Delete => {
                if let Some(row) = self.chosen.clone() {
                    cx.ui.emit(ListEvent::End(row));
                }
            }
            Key::Escape if self.chosen.is_some() => self.chosen = None,
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, event: &MouseEvent) -> bool {
        let rows = self.rows(cx.app).len();
        let room = (cx.ui.rect().h - 1).max(1) as usize;
        match event.kind {
            MouseKind::WheelUp => self.top = self.top.saturating_sub(3),
            MouseKind::WheelDown => self.top = (self.top + 3).min(rows.saturating_sub(room)),
            MouseKind::Motion => {
                self.hover = self.row_at(cx.app, event.y - cx.ui.rect().y);
                return false;
            }
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, _to: WidgetId) {
        self.hover = None;
        cx.ui.repaint();
    }

    fn click(&mut self, cx: &mut Cx<'_, Pulse, ListEvent>, at: Point) {
        let columns = Self::columns(cx.ui.rect().w);
        if at.y == 0 {
            let order = match at.x {
                x if x < columns.beats - BEATS => Order::Name,
                x if x < columns.cpu => Order::Beats,
                _ => Order::Memory,
            };
            cx.ui.emit(ListEvent::Sort(order));
        } else if let Some(row) = self.row_at(cx.app, at.y) {
            let again = self.chosen.as_ref() == Some(&row);
            self.chosen = Some(row);
            // the arrow opens at once, the rest of the row at the second click
            if at.x < 4 || again {
                self.unfold(None);
            }
        }
        cx.ui.repaint();
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let columns = Self::columns(w);
        Self::paint_head(app, canvas, columns);
        let room = (h - 1).max(0) as usize;
        let rows = self.rows(app);
        self.top = self.top.min(rows.len().saturating_sub(room));
        self.marks.begin(canvas);
        let mut canvas = canvas.clipped(Rect::new(0, 1, w, h - 1));
        let canvas = &mut canvas;
        let loads: HashMap<&str, &Load> = app.body.loads.iter().map(|l| (&*l.name, l)).collect();

        let mut lines = Vec::new();
        for (at, row) in rows.iter().enumerate() {
            let place = self.places.get(row).copied().unwrap_or(at as f32);
            let y = place - self.top as f32 + 1.0;
            if y <= 0.0 || y >= h as f32 {
                continue;
            }
            let Some(load) = loads.get(&**row.load()) else { continue };
            let current = self.chosen.as_ref() == Some(row);
            let hover = self.hover.as_ref() == Some(row);
            let mut bg = theme.panel_bg;
            if current || hover {
                if canvas.has_shapes() {
                    // the chosen row's light may still be on its way to it
                    let at =
                        self.beam.filter(|_| current).map_or(y, |at| at - self.top as f32 + 1.0);
                    self.shine(canvas, at, current, cx.focused());
                } else {
                    let ground = theme.overlay_ground();
                    bg = if current { ground.lifted(14) } else { ground };
                    canvas.fill_rect(Rect::new(0, y.round() as i32, w, 1), bg);
                }
            }
            lines.push((y, row, *load, [current, hover], bg));
        }
        let at: Vec<f32> = lines.iter().map(|line| line.0).collect();
        let clear = clear(&at, canvas.has_shapes());
        for ((y, row, load, ..), &clear) in lines.iter().zip(&clear) {
            if matches!(row, Row::Load(_)) && clear > 0.0 {
                self.draw(app, canvas, load, (*y, clear), columns);
            }
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let marks = (&self.marks.points, &self.marks.marks);
        canvas.drawing(Rect::new(0, 0, w, h), marks, still, theme.panel_bg);

        let ground = theme.overlay_ground();
        for ((y, row, load, [current, hover], bg), clear) in lines.into_iter().zip(clear) {
            if clear <= 0.0 {
                continue;
            }
            let ink = |fg: Color, bold| TextStyle { fg: fg.faded(ground, 1.0 - clear), bg, bold };
            let name_end = columns.beats - BEATS;
            match row {
                Row::Load(name) => {
                    let jump = self
                        .jumps
                        .get(name)
                        .map_or(0.0, |at| (1.0 - (app.now - at) as f32 / 2.5).clamp(0.0, 1.0));
                    let quiet = load.beats() < 0.05 && !hover;
                    let fg = if quiet { theme.dim } else { theme.text };
                    let fg = if current { theme.accent } else { fg };
                    let fg = fg.faded(heat(theme, MOST), jump);
                    if load.parts.len() > 1 {
                        let open = self.open.contains(name);
                        put(canvas, MARGIN, y, if open { "▾" } else { "▸" }, ink(theme.dim, false));
                    }
                    let count =
                        if load.count > 1 { format!(" ×{}", load.count) } else { String::new() };
                    let most = (name_end - 4 - width::of_text(&count)).max(4);
                    let shown = cut(name, most);
                    put(canvas, 4, y, &shown, ink(fg, load.beats() >= 9.95));
                    let after = 4 + width::of_text(&shown);
                    put(canvas, after, y, &count, ink(theme.dim, false));
                    let of = Figures { share: load.share, held: load.held.all() };
                    Self::paint_figures(canvas, columns, y, of, ink);
                }
                Row::Part(_, pid) => {
                    let Some(part) = load.parts.iter().find(|part| part.pid == *pid) else {
                        continue;
                    };
                    let threads = match part.threads {
                        1 => "1 thread".to_owned(),
                        n => format!("{n} threads"),
                    };
                    let last = load.parts.last().is_some_and(|last| last.pid == *pid);
                    put(canvas, 4, y, if last { "╰ " } else { "│ " }, ink(theme.faint, false));
                    let line = format!("{pid}  {threads}");
                    let color = if part.share > 0.0004 { theme.text } else { theme.dim };
                    let color = if current { theme.accent } else { color };
                    put(canvas, 6, y, &cut(&line, (name_end - 6).max(4)), ink(color, false));
                    let of = Figures { share: part.share, held: part.held.all() };
                    Self::paint_figures(canvas, columns, y, of, ink);
                }
            }
        }
    }
}

/// The text in at most `columns`, with "…" where it was longer.
fn cut(text: &str, columns: i32) -> String {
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
        assert!(up == 1.0 && next < 0.15 && (0.4..0.6).contains(&last), "{next} {last}");
        // in a terminal of cells only one of them is in a row
        assert_eq!(clear(&[2.4, 2.0, 3.0], false), [1.0, 0.0, 1.0]);
    }
}
