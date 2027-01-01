//! The chosen copy, all of it, and what can be done with it. Where there is none, why.

use std::sync::Arc;

use desk::copies::Kind;
use desk::sketch::cut;
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect, Size};

use super::foot::{Act, Foot};
use super::{Alone, Copies, SHOWN};
use crate::item::{Item, Sort, paths};
use crate::shelf::places;
use crate::words::{bytes, count, lasting, since};
use crate::wrap;

/// Columns left free at both sides.
const SIDE: i32 = 2;
/// Rows above what is shown, and below it.
const HEAD: i32 = 3;
const FOOT: i32 = 2;

#[derive(Default)]
pub struct WholeView {
    foot: Foot,
    /// What the rows are of: which copy, whether all of it, how wide, and the words looked for.
    of: Option<(u64, bool, i32, Vec<String>)>,
    rows: Vec<String>,
    top: i32,
    room: i32,
    pointer: Option<Point>,
}

impl Styled for WholeView {}

impl WholeView {
    pub fn scroll(&mut self, by: i32) {
        self.top = (self.top + by).clamp(0, (self.rows.len() as i32 - self.room).max(0));
    }

    /// Has the text in rows, once for each of its looks, and the first word found in sight.
    fn lay(&mut self, app: &Copies, columns: i32) {
        let Some(item) = app.chosen() else {
            (self.of, self.top) = (None, 0);
            return self.rows.clear();
        };
        let whole: Option<&Arc<str>> = app.texts.get(&item.copy.id);
        let of = (item.copy.id, whole.is_some(), columns, app.words.clone());
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let same = self.of.as_ref().is_some_and(|before| before.0 == of.0);
        let more = self.of.as_ref().is_some_and(|before| before.1 == of.1 && before.3 == of.3);
        let text = whole.map_or(&*item.copy.begins, |text| text);
        let rows = match item.copy.kind {
            Kind::Text => wrap::rows(beginning(text), columns),
            Kind::Files => paths(beginning(text)).into_iter().map(|path| (0, path)).collect(),
            Kind::Picture => Vec::new(),
        };
        self.rows = rows.into_iter().map(|(_, row)| row).collect();
        if !(same && more) {
            let first = self.rows.iter().position(|row| !places(row, &app.words).is_empty());
            let first = first.filter(|_| !app.words.is_empty()).unwrap_or(0) as i32;
            self.top = if first < self.room - 2 { 0 } else { first - 2 };
        }
        self.of = Some(of);
        self.scroll(0);
    }

    fn act_at(&self, at: Point, h: i32) -> Option<Act> {
        self.foot.at(at.x).filter(|_| at.y == h - 1)
    }
}

/// As much of a text as is shown.
fn beginning(text: &str) -> &str {
    &text[..text.floor_char_boundary(SHOWN)]
}

/// What it is, and what there is to say of that.
fn told(app: &Copies, item: &Item) -> (String, String) {
    let whole = app.texts.get(&item.copy.id).map_or(&*item.copy.begins, |text| text);
    let is_all = !item.copy.has_more() || app.texts.contains_key(&item.copy.id);
    match item.sort {
        Sort::Text => {
            let letters = count(whole.chars().count(), "letter", "letters");
            let lines = count(whole.lines().count(), "line", "lines");
            let size = bytes(item.copy.bytes);
            let told = if is_all { format!("{letters}, {lines}") } else { size };
            ("Text".into(), told)
        }
        Sort::Link => ("Link".into(), String::new()),
        Sort::Color(_) => ("Colour".into(), String::new()),
        Sort::Files => {
            let files = paths(whole).len();
            (if files == 1 { "File".into() } else { count(files, "file", "files") }, String::new())
        }
        Sort::Picture => {
            let size = bytes(item.copy.bytes);
            let pixels = item.copy.size != [0, 0];
            let told = if pixels { format!("{}, {size}", item.line) } else { size };
            ("Picture".into(), told)
        }
    }
}

/// A colour as its numbers.
fn numbers(color: Color) -> [String; 3] {
    let rgb = [color.r(), color.g(), color.b()];
    let [r, g, b] = rgb.map(|part| f32::from(part) / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (light, span) = ((most + least) / 2.0, most - least);
    let turn = match () {
        () if span == 0.0 => 0.0,
        () if most == r => ((g - b) / span).rem_euclid(6.0),
        () if most == g => (b - r) / span + 2.0,
        () => (r - g) / span + 4.0,
    };
    let full = if span == 0.0 { 0.0 } else { span / (1.0 - (2.0 * light - 1.0).abs()) };
    let [r, g, b] = rgb;
    [
        format!("#{r:02x}{g:02x}{b:02x}"),
        format!("rgb({r}, {g}, {b})"),
        format!("hsl({:.0}, {:.0}%, {:.0}%)", turn * 60.0, full * 100.0, light * 100.0),
    ]
}

/// What there is to say where there are no copies.
fn nothing(app: &Copies) -> Option<(&'static str, String)> {
    let (what, why) = match app.alone {
        Some(Alone::NoDesktop) => (
            "There is no xic here",
            "xic is what keeps the things you copy, so this only works on its desktop.",
        ),
        Some(Alone::NoKeeper) => {
            ("Nobody keeps your copies yet", "xic does from when you log in the next time.")
        }
        // it is about to be told
        None if !app.shelf.is_all => return None,
        None if app.shelf.rules.is_some_and(|rules| rules.most == 0) => (
            "Your copies are not kept",
            "The settings have that off. Settings \u{2192} Clipboard turns it on again.",
        ),
        None => {
            let lasts = app.shelf.rules.map_or(0, |rules| rules.lasts);
            let until = if lasts == 0 { "until you log out".into() } else { lasting(lasts) };
            let why = format!(
                "What you copy shows up here, text, files and pictures. It is kept in memory \
                 {until}, and what a password manager copies is left out."
            );
            return Some(("You have not copied anything yet", why));
        }
    };
    Some((what, why.to_owned()))
}

impl Widget<Copies> for WholeView {
    type Event = Act;

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Copies, Act>) {
        let rect = cx.ui.rect();
        let room = Size::new((rect.w - 2 * SIDE).max(0), (rect.h - HEAD - FOOT).max(0));
        self.room = room.h;
        if std::mem::replace(&mut cx.app.room, room) != room {
            cx.app.want_chosen();
        }
        self.lay(cx.app, room.w);
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Copies, Act>, event: &MouseEvent) -> bool {
        match event.kind {
            MouseKind::WheelUp => self.scroll(-3),
            MouseKind::WheelDown => self.scroll(3),
            MouseKind::Motion => {
                let at = Point::new(event.x - cx.ui.rect().x, event.y - cx.ui.rect().y);
                if self.pointer.replace(at) != Some(at) {
                    cx.ui.repaint();
                }
                return false;
            }
            _ => return false,
        }
        true
    }

    fn scrollable(&self, _cx: &View<'_, Copies>) -> bool {
        self.rows.len() as i32 > self.room
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Copies, Act>, _to: WidgetId) {
        self.pointer = None;
        cx.ui.repaint();
    }

    fn pointer_shape(&self, cx: &View<'_, Copies>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let at = Point::new(at.x - rect.x, at.y - rect.y);
        self.act_at(at, rect.h).map(|_| PointerShape::Hand)
    }

    fn click(&mut self, cx: &mut Cx<'_, Copies, Act>, at: Point) {
        if let Some(act) = self.act_at(at, cx.ui.rect().h) {
            cx.ui.emit(act);
        }
    }

    fn paint(&mut self, cx: &View<'_, Copies>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        let wide = w - 2 * SIDE;
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        let strong = |fg| TextStyle { bold: true, ..ink(fg) };
        if app.shelf.items().is_empty() {
            if let Some((what, why)) = nothing(app) {
                let wide = (w - 8).clamp(1, 56);
                let (x, y) = ((w - wide) / 2, (h / 3).max(0));
                canvas.text(x, y, &cut(what, wide), strong(theme.text));
                canvas.wrapped(x, y + 2, wide, &why, ink(theme.dim), 6);
            }
            return;
        }
        let Some(item) = app.chosen() else { return };
        let (what, more) = told(app, item);
        let x = SIDE + canvas.text(SIDE, 0, &what, strong(theme.text)) + 2;
        canvas.text(x, 0, &cut(&more, w - SIDE - x), ink(theme.dim));
        let when = since(app.age(item));
        if app.shelf.now == Some(item.copy.id) {
            let x = SIDE + canvas.text(SIDE, 1, "on the clipboard", ink(theme.accent));
            canvas.text(x, 1, &format!(", copied {when}"), ink(theme.dim));
        } else {
            canvas.text(SIDE, 1, &format!("copied {when}"), ink(theme.dim));
        }

        let on = self.pointer.and_then(|at| self.act_at(at, h));
        self.foot.paint(app, canvas, [SIDE, h - 1, w - SIDE], on);
        let area = Rect::new(SIDE, HEAD, wide, (h - HEAD - FOOT).max(0));
        if area.is_empty() {
            return;
        }
        match item.sort {
            Sort::Picture => {
                let id = item.copy.id;
                match (app.large.as_ref().filter(|large| large.id == id), app.small.get(&id)) {
                    (Some(large), _) => {
                        let at = Rect::new(area.x, area.y, large.cells.w, large.cells.h);
                        canvas.picture(at, large.picture.id(), area, theme.panel_bg);
                    }
                    (None, Some(None)) => {
                        let why = "It can't be shown here. Copying it again works all the same.";
                        canvas.wrapped(area.x, area.y, wide, why, ink(theme.dim), 3);
                    }
                    (None, _) => {}
                }
            }
            Sort::Color(color) => {
                let high = (area.h - 4).clamp(1, 6);
                canvas.fill_rect(Rect::new(area.x, area.y, wide.min(24), high), color);
                for (nth, line) in numbers(color).iter().enumerate() {
                    let y = area.y + high + 1 + nth as i32;
                    if y < area.bottom() {
                        canvas.text(area.x, y, line, ink(theme.text));
                    }
                }
            }
            sort => {
                canvas.scrolls(area, self.top);
                let shown = self.rows.iter().skip(self.top as usize).take(area.h as usize);
                for (y, row) in (area.y..).zip(shown) {
                    self.paint_row(app, canvas, (area.x, y, wide), row, sort);
                }
                let below = self.rows.len() as i32 - self.top - area.h;
                if below > 0 {
                    let more = count(below as usize, "more line", "more lines");
                    canvas.text_right(h - 2, &more, ink(theme.faint), SIDE);
                }
            }
        }
    }
}

impl WholeView {
    fn paint_row(
        &self,
        app: &Copies,
        canvas: &mut Canvas<'_>,
        (x, y, wide): (i32, i32, i32),
        row: &str,
        sort: Sort,
    ) {
        let theme = canvas.theme();
        let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
        if sort == Sort::Files {
            // the name is what one looks for, and the folder is where it is
            let name = row.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
            let (folder, name) = row.split_at(name);
            let name = cut(name, wide);
            let folder = cut(folder, (wide - width::of_text(&name)).max(0));
            let at = x + canvas.text(x, y, &folder, ink(theme.dim));
            canvas.text(at, y, &name, ink(theme.text));
        } else {
            let fg = if sort == Sort::Link { desk::shade::mark(theme) } else { theme.text };
            canvas.text(x, y, row, ink(fg));
        }
        for place in places(row, &app.words) {
            let at = x + width::of_text(&row[..place.start]);
            let found = TextStyle { bold: true, ..ink(theme.accent) };
            canvas.text(at, y, &row[place], found);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_said_in_three_ways() {
        let said = |r, g, b| numbers(Color::rgb(r, g, b));
        assert_eq!(said(255, 170, 0), ["#ffaa00", "rgb(255, 170, 0)", "hsl(40, 100%, 50%)"]);
        assert_eq!(said(0, 0, 255)[2], "hsl(240, 100%, 50%)");
        assert_eq!(said(255, 0, 64)[2], "hsl(345, 100%, 50%)");
        assert_eq!(said(20, 20, 20)[2], "hsl(0, 0%, 8%)");
    }
}
