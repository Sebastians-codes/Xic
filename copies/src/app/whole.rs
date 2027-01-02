//! The chosen copy, all of it, and what can be done with it. Where there is none, why.

use std::sync::Arc;

use desk::Beat;
use desk::glide::{go, quick};
use desk::sketch::{LIES, Shelf, Sketch, cut, figures_wide};
use qxtui::core::canvas::Canvas;
use qxtui::core::{Cx, Flags, Styled, View, Widget, WidgetId};
use qxtui::render::drawing::Camera;
use qxtui::render::{TextStyle, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::{Color, Point, Rect, Size};

use super::foot::{Act, Foot};
use super::{Alone, Copies, SHOWN, look, sign};
use crate::item::{Item, Sort, paths};
use crate::page::{Before, Page, Row};
use crate::shelf::places;
use crate::words::{bytes, count, lasting, since};

/// Columns left free at both sides.
const SIDE: i32 = 2;
/// Rows above what is shown, of which the first is its title, and below it.
const HEAD: i32 = 2;
const FOOT: i32 = 2;
/// The rows large figures have at most, and at least, and those left free below them.
const LARGE: f32 = 3.2;
const SMALL: f32 = 1.6;
const AIR: i32 = 2;
/// How much of one that was just chosen is seen at once.
const AT_ONCE: f32 = 0.35;

#[derive(Default)]
pub struct WholeView {
    foot: Foot,
    marks: Sketch,
    /// What the page is of: which copy, whether all of it, how wide, and the words looked for.
    of: Option<(u64, bool, i32, Vec<String>)>,
    page: Page,
    top: i32,
    room: i32,
    /// The title's row: below the list one is left free above it.
    title: i32,
    pointer: Option<Point>,
    /// How much of it is seen, 0 to 1.
    seen: f32,
    beat: Beat,
}

impl Styled for WholeView {}

impl WholeView {
    pub fn scroll(&mut self, by: i32) {
        self.top = (self.top + by).clamp(0, (self.page.rows.len() as i32 - self.room).max(0));
    }

    /// Has the text in rows, once for each of its looks, and the first word found in sight.
    fn lay(&mut self, app: &Copies, columns: i32) {
        let Some(item) = app.chosen() else {
            (self.of, self.top) = (None, 0);
            return self.page = Page::default();
        };
        let whole: Option<&Arc<str>> = app.texts.get(&item.copy.id);
        let of = (item.copy.id, whole.is_some(), columns, app.shelf.words().to_vec());
        if self.of.as_ref() == Some(&of) {
            return;
        }
        let same = self.of.as_ref().is_some_and(|before| before.0 == of.0);
        let more = self.of.as_ref().is_some_and(|before| before.1 == of.1 && before.3 == of.3);
        if !same {
            self.seen = AT_ONCE;
        }
        let text = whole.map_or(&*item.copy.begins, |text| text);
        self.page = Page::of(item.sort, beginning(text), columns);
        if !(same && more) {
            let has = |row: &Row| !places(&row.text, app.shelf.words()).is_empty();
            let first = self.page.rows.iter().position(has);
            let first = first.filter(|_| !app.shelf.words().is_empty()).unwrap_or(0) as i32;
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
        Sort::Text | Sort::Code => {
            let letters = count(whole.chars().count(), "letter", "letters");
            let lines = count(whole.lines().count(), "line", "lines");
            let size = bytes(item.copy.bytes);
            let told = if is_all { format!("{letters}, {lines}") } else { size };
            (if item.sort == Sort::Code { "Code" } else { "Text" }.into(), told)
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
            let told = if pixels { format!("{}, {size}", item.under) } else { size };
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
        self.title = if cx.app.beside { 0 } else { 1 };
        let above = self.title + HEAD;
        let room = Size::new((rect.w - 2 * SIDE).max(0), (rect.h - above - FOOT).max(0));
        self.room = room.h;
        if std::mem::replace(&mut cx.app.room, room) != room {
            cx.app.want_chosen();
        }
        self.lay(cx.app, room.w);
        let since = self.beat.since(cx);
        let moving = go(&mut self.seen, 1.0, quick(since) * 0.8, 0.02);
        self.beat.goes_on(cx, moving);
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
        self.page.rows.len() as i32 > self.room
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

    fn animate(&mut self, _cx: &mut Cx<'_, Copies, Act>, _key: u32, _value: f32) {}

    fn paint(&mut self, cx: &View<'_, Copies>, canvas: &mut Canvas<'_>) {
        let (app, theme) = (cx.app, cx.theme());
        canvas.fill(theme.panel_bg);
        let (w, h) = (canvas.width(), canvas.height());
        self.marks.begin(canvas);
        if app.shelf.items().is_empty() {
            return self.paint_nothing(app, canvas);
        }
        let Some(item) = app.chosen() else { return };
        let wide = w - 2 * SIDE;
        let area = Rect::new(SIDE, self.title + HEAD, wide, self.room);
        let large = self.draw(app, canvas, item, area);
        self.paint_title(app, canvas, item);
        let on = self.pointer.and_then(|at| self.act_at(at, h));
        self.foot.paint(app, canvas, [SIDE, h - 1, w - SIDE], on);
        if area.is_empty() {
            return;
        }
        match item.sort {
            Sort::Picture => self.paint_picture(app, canvas, item, area),
            Sort::Color(color) => self.paint_color(canvas, color, (area, large)),
            // what is read large is not said again, but where it was found
            _ if large > 0 && app.shelf.words().is_empty() => {}
            sort => {
                let free = if large > 0 { large + AIR } else { 0 };
                let area = Rect::new(area.x, area.y + free, area.w, (area.h - free).max(0));
                self.paint_rows(app, canvas, sort, area);
            }
        }
    }
}

impl WholeView {
    fn ink(&self, canvas: &Canvas<'_>, fg: Color) -> TextStyle {
        let theme = canvas.theme();
        let fg = fg.faded(theme.overlay_ground(), 1.0 - self.seen);
        TextStyle { fg, bg: theme.panel_bg, bold: false }
    }

    /// All that is drawn and not written: the line from the list, large figures, a colour. Answers the
    /// rows that figures took of `area`, 0 where there are none.
    fn draw(&mut self, app: &Copies, canvas: &mut Canvas<'_>, item: &Item, area: Rect) -> i32 {
        let (theme, units, w, h) =
            (canvas.theme(), canvas.units(), canvas.width(), canvas.height());
        let glides = canvas.has_shapes();
        if glides {
            let foot = (self.title as f32 + 1.0 - LIES) * units.row;
            // it goes on as it came from the list
            let (from, there) = if app.beside { (0.0, 1.0) } else { (SIDE as f32 * 2.0, 0.0) };
            self.marks.led([from, foot], w as f32 * 2.0, theme.accent, there);
        }
        let mut rows = 0;
        let (left, top) = (area.x as f32 * 2.0, area.y as f32 * units.row);
        let large = match item.sort {
            Sort::Color(color) if area.h >= 4 => {
                let [hex, ..] = numbers(color);
                let radius = (LARGE / 2.0 + 0.15) * units.row;
                if glides {
                    let middle = [left + radius, top + LARGE / 2.0 * units.row];
                    self.marks.glow(middle, radius, 3.8, color, 0.3 * self.seen);
                    self.marks.disc(middle, radius, color, self.seen);
                }
                Some((hex, left + radius * 2.0 + 6.0))
            }
            _ => self.page.large.clone().map(|large| (large, left)),
        };
        if let Some((text, x)) = large {
            // as large as there is room for, and not at all where it would be as small as a text
            let room = (area.x + area.w) as f32 * 2.0 - x;
            let high = (room / figures_wide(&text) / units.row).min(LARGE).min(area.h as f32 - 2.0);
            if high >= SMALL {
                let ink = self.ink(canvas, theme.text).fg;
                let y = match item.sort {
                    Sort::Color(_) => top + (LARGE - high * 0.62) / 2.0 * units.row,
                    _ => top + 0.2 * units.row,
                };
                let high = if matches!(item.sort, Sort::Color(_)) { high * 0.62 } else { high };
                self.marks.figures(&text, [x, y], high * units.row, 0.5, ink);
                rows = (high + 0.3).ceil() as i32;
            }
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        canvas.drawing(Rect::new(0, 0, w, h), self.marks.drawn(), still, theme.panel_bg);
        rows
    }

    /// What it is, how much of it, and when it was copied.
    fn paint_title(&self, app: &Copies, canvas: &mut Canvas<'_>, item: &Item) {
        let (theme, y, end) = (canvas.theme(), self.title, canvas.width() - SIDE);
        let (what, more) = told(app, item);
        let family = item.sort.family();
        let color = match item.sort {
            Sort::Text => theme.text,
            _ => look::colour(family, theme),
        };
        let bold = TextStyle { bold: true, ..self.ink(canvas, color) };
        let dim = self.ink(canvas, theme.dim);
        let x = SIDE + canvas.text(SIDE, y, &what, bold) + 2;
        let when = since(app.age(item));
        let is_now = app.shelf.now == Some(item.copy.id);
        let now = if is_now { "on the clipboard" } else { "" };
        let when = if is_now { format!(", copied {when}") } else { format!("copied {when}") };
        let much = width::of_text(&more);
        // what there is no room for goes: how much it is last of all
        let room = end - x - much - 2;
        let [wide_now, wide_when] = [now, &when].map(width::of_text);
        let (now, when) = match room {
            _ if wide_now + wide_when <= room => (now, &*when),
            _ if wide_now <= room => (now, ""),
            _ => ("", ""),
        };
        canvas.text(x, y, &cut(&more, end - x), dim);
        let at = end - width::of_text(now) - width::of_text(when);
        let at = at + canvas.text(at, y, now, self.ink(canvas, theme.accent));
        canvas.text(at, y, when, dim);
    }

    fn paint_picture(&self, app: &Copies, canvas: &mut Canvas<'_>, item: &Item, area: Rect) {
        let (theme, id) = (canvas.theme(), item.copy.id);
        match (app.large.as_ref().filter(|large| large.id == id), app.small.get(&id)) {
            (Some(large), _) => {
                let Size { w, h } = large.cells;
                let at = Rect::new(area.x + ((area.w - w) / 2).max(0), area.y, w, h);
                canvas.picture(at, large.picture.id(), area, theme.panel_bg);
            }
            (None, Some(None)) => {
                let why = "It can't be shown here. Copying it again works all the same.";
                canvas.wrapped(area.x, area.y, area.w, why, self.ink(canvas, theme.dim), 3);
            }
            (None, _) => {}
        }
    }

    /// The numbers of a colour below what was drawn of it; the first one may have been `large`.
    fn paint_color(&self, canvas: &mut Canvas<'_>, color: Color, (area, large): (Rect, i32)) {
        let theme = canvas.theme();
        let high = if area.h < 4 { 0 } else { LARGE.ceil() as i32 };
        if !canvas.has_shapes() {
            canvas.fill_rect(Rect::new(area.x, area.y, area.w.min(8), high), color);
        }
        let skipped = usize::from(large > 0);
        let names = ["hex", "rgb", "hsl"];
        for (y, (name, number)) in (area.y + high + i32::from(high > 0)..area.bottom())
            .zip(names.iter().zip(numbers(color)).skip(skipped))
        {
            canvas.text(area.x, y, name, self.ink(canvas, theme.dim));
            canvas.text(area.x + 5, y, &number, self.ink(canvas, theme.text));
        }
    }

    fn paint_rows(&self, app: &Copies, canvas: &mut Canvas<'_>, sort: Sort, area: Rect) {
        let theme = canvas.theme();
        canvas.scrolls(area, self.top);
        let shown = self.page.rows.iter().skip(self.top as usize).take(area.h as usize);
        for (y, row) in (area.y..).zip(shown) {
            self.paint_row(app, canvas, (area.x, y), row, sort);
        }
        let below = self.page.rows.len() as i32 - self.top - area.h;
        if below > 0 {
            let more = count(below as usize, "more line", "more lines");
            canvas.text_right(area.bottom(), &more, self.ink(canvas, theme.dim), SIDE);
        }
    }

    fn paint_row(
        &self,
        app: &Copies,
        canvas: &mut Canvas<'_>,
        (left, y): (i32, i32),
        row: &Row,
        sort: Sort,
    ) {
        let theme = canvas.theme();
        let mut x = left + self.page.before;
        match row.before {
            Before::Line(number) => {
                let faint = theme.dim.mix(theme.overlay_ground(), 0.45);
                let number = number.to_string();
                let at = x - 2 - width::of_text(&number);
                canvas.text(at, y, &number, self.ink(canvas, faint));
            }
            Before::File(file) => {
                let (mark, color) = look::file(file, theme);
                sign(canvas, Rect::new(x, y, 3, 1), mark, self.ink(canvas, color));
                x += 3;
            }
            Before::Nothing => {}
        }
        canvas.text(x, y, &row.text, self.ink(canvas, theme.text));
        for (piece, tone) in &row.tones {
            let (color, bold) = match look::tone(*tone, theme) {
                (_, true) if sort == Sort::Link => (look::colour(sort.family(), theme), true),
                look => look,
            };
            let at = x + width::of_text(&row.text[..piece.start]);
            canvas.text(
                at,
                y,
                &row.text[piece.clone()],
                TextStyle { bold, ..self.ink(canvas, color) },
            );
        }
        for place in places(&row.text, app.shelf.words()) {
            let at = x + width::of_text(&row.text[..place.start]);
            let found = TextStyle { bold: true, ..self.ink(canvas, theme.accent) };
            canvas.text(at, y, &row.text[place], found);
        }
    }

    /// Why there is nothing, on a line with light on it.
    fn paint_nothing(&mut self, app: &Copies, canvas: &mut Canvas<'_>) {
        let Some((what, why)) = nothing(app) else { return };
        let (theme, units, w, h) =
            (canvas.theme(), canvas.units(), canvas.width(), canvas.height());
        let wide = (w - 8).clamp(1, 56);
        let (x, y) = ((w - wide) / 2, (h / 3).max(0));
        if canvas.has_shapes() {
            let across = [x - 1, x + wide].map(|x| units.of(x, 0)[0]);
            let foot = (y as f32 + 1.0 - LIES) * units.row;
            self.marks.shelf(Shelf { across, foot, high: units.row * 1.6 }, theme.accent, 0.8);
            let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
            canvas.drawing(Rect::new(0, 0, w, h), self.marks.drawn(), still, theme.panel_bg);
        }
        let ink = |fg, bold| TextStyle { fg, bg: theme.panel_bg, bold };
        canvas.text(x, y, &cut(what, wide), ink(theme.text, true));
        canvas.wrapped(x, y + 2, wide, &why, ink(theme.dim, false), 6);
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
