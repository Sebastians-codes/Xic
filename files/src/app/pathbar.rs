//! Back, forward and up, and the path as parts to click.

use std::path::{Path, PathBuf};

use qxtui::Rect;
use qxtui::core::MenuItem;
use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::theme::ThemeRole;
use qxtui::core::{Cx, Drag, DropEffect, Flags, Id, Offer, Styled, Ui, View, Widget, WidgetId};
use qxtui::layout::Direction;
use qxtui::render::{Style, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};
use qxtui::widgets::TextField;

use super::before::Seen;
use super::carry;
use super::paint::{ink, sign};
use super::places::{self, ShelfKind};
use super::{Files, Msg};
use crate::read::Within;
use crate::settings::View as ViewKind;

#[derive(Clone, PartialEq, Eq)]
enum Act {
    Back,
    Forward,
    Up,
    Go(PathBuf),
    /// The path as text.
    Write,
    Grid,
    Size(isize),
    Search,
    Two,
}

#[derive(Default)]
pub struct PathBar {
    /// The side it stands over; `None` for the one across the window.
    side: Option<bool>,
    /// What was painted where: from a column, so many cells.
    spots: Vec<(i32, i32, Act)>,
    hover: Option<i32>,
    calm: bool,
}

/// The path's parts from the root, the home folder standing for all above it.
fn parts(path: &Path, home: &Path) -> Vec<(String, PathBuf)> {
    let mut parts = Vec::new();
    for above in path.ancestors() {
        if above == home {
            parts.push(("Home".to_owned(), above.to_owned()));
            break;
        }
        let name = match above.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => "/".to_owned(),
        };
        parts.push((name, above.to_owned()));
    }
    parts.reverse();
    parts
}

/// What the bar has room for besides the way up, and the columns the path has.
struct Room {
    past: bool,
    size: bool,
    two: bool,
    search: bool,
    view: bool,
    path: (i32, i32),
}

/// The folder's own name matters most: the buttons, which all have keys, make room for it, the
/// two that go through the past first, then the sizes, and the view's last.
fn room(seen: &Seen<'_>, parts: &[(String, PathBuf)], width: i32) -> Room {
    let grid = seen.usage.is_none() && seen.view.view == ViewKind::Grid;
    let dots = if parts.len() > 1 { 4 } else { 0 };
    let need = 8 + dots + parts.last().map_or(0, |part| width::of_text(&part.0));
    let mut room =
        Room { past: true, size: grid, two: true, search: true, view: true, path: (0, 0) };
    let end = |room: &Room| {
        let three = i32::from(room.search) + i32::from(room.two) + i32::from(room.view);
        width - 4 * three - 7 * i32::from(room.size)
    };
    if end(&room) < need {
        room.size = false;
    }
    if end(&room) < need {
        room.search = false;
    }
    if end(&room) < need {
        room.two = false;
    }
    if end(&room) < need {
        room.view = false;
    }
    room.past = need + 6 <= end(&room);
    let start = if room.past { 12 } else { 6 };
    room.path = (start, end(&room).max(start));
    room
}

/// The parts that show: where a shelf's list is kept is nobody's business, it has its name and
/// no way up.
fn shown(seen: &Seen<'_>, home: &Path) -> Vec<(String, PathBuf)> {
    match seen.shelf.filter(|kind| *kind != ShelfKind::Archive) {
        Some(kind) => vec![(kind.name().to_owned(), seen.path.to_owned())],
        None => parts(seen.path, home),
    }
}

impl Styled for PathBar {}

impl PathBar {
    pub fn of(right: bool) -> PathBar {
        PathBar { side: Some(right), ..PathBar::default() }
    }

    /// Puts `field` where `bar` has the path.
    pub fn hold(
        app: &Files,
        ui: &mut Ui<Files>,
        bar: Id<PathBar>,
        field: TextField,
    ) -> Id<TextField> {
        let side = ui.get(bar).and_then(|bar| bar.side);
        let (from, to) = PathBar::path_room(app, side, ui.rect(bar).w);
        if let Some(style) = ui.style_mut(bar) {
            (style.direction, style.pad_x) = (Direction::Row, from);
        }
        // the room kept free at its left is kept at the right too, where it may lie over it
        let field = field.width(to - from).height(1).styled(|style| style.shrink = 0.0);
        ui.add(bar, field)
    }

    fn path_room(app: &Files, side: Option<bool>, width: i32) -> (i32, i32) {
        let seen = app.seen_at(side.unwrap_or(app.sides().right));
        room(&seen, &shown(&seen, app.home()), width).path
    }

    /// The field that has the path's place while it is written in.
    fn field(app: &Files, me: WidgetId) -> Option<Id<TextField>> {
        app.writing.as_ref().filter(|writing| writing.bar.raw() == me).map(|writing| writing.field)
    }

    fn spot(&self, x: i32) -> Option<&(i32, i32, Act)> {
        self.spots.iter().find(|(from, cells, _)| x >= *from && x < from + cells)
    }

    /// A button that says `said`, drawn as the sign it stands for if it is one.
    fn chip(
        &mut self,
        canvas: &mut Canvas<'_>,
        x: i32,
        (drawn, said): (Option<Sign>, &str),
        act: Act,
        on: bool,
    ) -> i32 {
        let theme = canvas.theme();
        let cells = width::of_text(said) + 2;
        let hover = on && self.hover.is_some_and(|at| at >= x && at < x + cells);
        let ground = match act {
            _ if hover => theme.faint,
            Act::Go(_) => canvas.color(ThemeRole::Field),
            _ => theme.panel_bg,
        };
        if hover {
            let area = Rect::new(x, 0, cells, 1);
            let state = PartState { hover, ..PartState::default() };
            canvas.part(Part::Control(ground), area, state);
            canvas.fill_rect(area, ground);
        }
        let tint = match () {
            () if !on => theme.faint,
            () if self.calm => theme.dim,
            () => theme.text,
        };
        let style = ink(tint, ground);
        match drawn {
            Some(drawn) => sign(canvas, Rect::new(x, 0, cells, 1), (drawn, said), style),
            None => _ = canvas.text(x + 1, 0, said, style),
        }
        if on {
            self.spots.push((x, cells, act));
        }
        x + cells
    }
}

impl Widget<Files> for PathBar {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    // the room for the path changes with the buttons, and they with the view
    fn prepare(&mut self, cx: &mut Cx<'_, Files, ()>) {
        let me = cx.ui.me();
        let Some(field) = PathBar::field(cx.app, me) else { return };
        let (from, to) = PathBar::path_room(cx.app, self.side, cx.ui.rect().w);
        if cx.ui.style(me).is_some_and(|style| style.pad_x != from)
            && let Some(style) = cx.ui.style_mut(me)
        {
            style.pad_x = from;
        }
        if cx.ui.style(field).is_some_and(|style| style.width != Some(to - from))
            && let Some(style) = cx.ui.style_mut(field)
        {
            style.width = Some(to - from);
        }
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        canvas.fill(theme.panel_bg);
        self.spots.clear();
        if !cx.hovered() {
            self.hover = None;
        }
        let seen = cx.app.seen_at(self.side.unwrap_or(cx.app.sides().right));
        self.calm = seen.calm;
        let shelf = seen.shelf.filter(|kind| *kind != ShelfKind::Archive);
        let parts = shown(&seen, cx.app.home());
        let cells = |part: &(String, PathBuf)| width::of_text(&part.0) + 4;
        let usage = seen.usage.is_some();
        let grid = !usage && seen.view.view == ViewKind::Grid;
        let room = room(&seen, &parts, canvas.width());
        let mut x = 1;
        if room.past {
            x = self.chip(canvas, x, (Some(Sign::ChevronLeft), "‹"), Act::Back, seen.back);
            x = self.chip(canvas, x, (Some(Sign::ChevronRight), "›"), Act::Forward, seen.forward);
        }
        let up = shelf.is_none() && seen.path.parent().is_some();
        self.chip(canvas, x, (Some(Sign::ArrowUp), "↑"), Act::Up, up);
        // how the folder shows, at the right
        let mut right = canvas.width();
        if room.view {
            right -= 4;
            // from disk use the one way that is not there already is back to the folder
            let list = grid || usage;
            let look = if list { (Some(Sign::List), "≡") } else { (Some(Sign::Grid), "▦") };
            self.chip(canvas, right, look, Act::Grid, true);
        }
        if room.search {
            right -= 4;
            self.chip(canvas, right, (Some(Sign::Search), "⌕"), Act::Search, true);
        }
        if room.two {
            right -= 4;
            self.chip(canvas, right, (Some(Sign::Halves), "◫"), Act::Two, true);
        }
        if room.size {
            right -= 7;
            let next = self.chip(canvas, right, (Some(Sign::Minus), "−"), Act::Size(-1), true);
            self.chip(canvas, next, (Some(Sign::Plus), "+"), Act::Size(1), true);
        }
        // a field, as it is one to write in
        let (mut x, end) = room.path;
        let ground = canvas.color(ThemeRole::Field);
        let area = Rect::new(x, 0, end - x, 1);
        let state = PartState { hover: cx.hovered(), ..PartState::default() };
        canvas.part(Part::Field(ground), area, state);
        canvas.fill_rect(area, ground);
        if PathBar::field(cx.app, cx.me()).is_some() {
            return;
        }
        // the folder itself matters most: drop from the front until the rest fits
        let mut first = 0;
        while first + 1 < parts.len() && x + parts[first..].iter().map(cells).sum::<i32>() > end {
            first += 1;
        }
        let dim = ink(theme.dim, ground);
        let step = |canvas: &mut Canvas<'_>, x| {
            sign(canvas, Rect::new(x, 0, 1, 1), (Sign::ChevronRight, "›"), dim);
        };
        if first > 0 {
            canvas.text(x, 0, "…", dim);
            step(canvas, x + 2);
            x += 4;
        }
        for (at, (mut name, path)) in parts.into_iter().enumerate().skip(first) {
            if at > first {
                step(canvas, x);
                x += 1;
            }
            // a name longer than all the room is cut, not drawn over the buttons
            if x + width::of_text(&name) + 2 > end {
                while !name.is_empty() && x + width::of_text(&name) + 3 > end {
                    name.pop();
                }
                name.push('…');
            }
            x = self.chip(canvas, x, (None, &name), Act::Go(path), true);
        }
        // the folder of the half in use stands out from the other's
        if let Some(&(from, cells, _)) = self.spots.last()
            && self.side.is_some()
            && !self.calm
        {
            canvas.style(from + 1, 0, cells - 2, Style::BOLD | Style::UNDERLINE);
        }
        if x < end {
            self.spots.push((x, end - x, Act::Write));
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        if event.kind != MouseKind::Motion {
            return false;
        }
        let x = event.x - cx.ui.rect().x;
        let before = self.hover.replace(x).and_then(|at| self.spot(at).map(|spot| spot.0));
        before != self.spot(x).map(|spot| spot.0)
    }

    fn pointer_shape(&self, cx: &View<'_, Files>, at: qxtui::Point) -> Option<PointerShape> {
        self.spot(at.x - cx.rect().x).map(|(_, _, act)| match act {
            Act::Write => PointerShape::Text,
            _ => PointerShape::Hand,
        })
    }

    fn menu(&self, _cx: &View<'_, Files>, at: qxtui::Point) -> Vec<MenuItem<Msg>> {
        match self.spot(at.x) {
            Some((_, _, Act::Go(path))) => places::open_here(path),
            _ => Vec::new(),
        }
    }

    fn click(&mut self, cx: &mut Cx<'_, Files, ()>, at: qxtui::Point) {
        let Some((_, _, act)) = self.spot(at.x) else { return };
        match act.clone() {
            Act::Back => cx.app.back(&mut cx.ui),
            Act::Forward => cx.app.forward(&mut cx.ui),
            Act::Up => cx.app.up(&mut cx.ui),
            // the folder one is in already is there to be written over
            Act::Go(path) if cx.app.shows_only(&path) => cx.app.write_path(&mut cx.ui),
            Act::Go(path) => cx.app.open(&mut cx.ui, path),
            Act::Write => cx.app.write_path(&mut cx.ui),
            Act::Grid if cx.app.tab().usage.is_some() => cx.app.leave_usage(&mut cx.ui),
            Act::Grid => cx.app.toggle_grid(),
            Act::Size(by) => cx.app.resize_grid(by),
            Act::Search => cx.app.open_find(&mut cx.ui, Within::Names),
            Act::Two => cx.app.toggle_two(&mut cx.ui),
        }
        cx.app.changed(&mut cx.ui);
    }

    fn drag_over(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &mut Drag,
        at: qxtui::Point,
    ) -> DropEffect {
        let part = match self.spot(at.x) {
            Some((_, _, Act::Go(path))) if drag.offer().is_none_or(Offer::is_placed) => {
                Some(path.clone())
            }
            _ => None,
        };
        let effect = part.as_ref().map_or(DropEffect::None, |path| cx.app.drop_answer(drag, path));
        let lit = (effect != DropEffect::None).then_some(at.x);
        if let Some(into) = part.filter(|_| lit.is_some()) {
            let spot = carry::Spot { into, opens: Some(self.side), marks: false };
            *cx.app.spot.borrow_mut() = Some(spot);
        }
        cx.app.coming(&mut cx.ui, drag, effect);
        if std::mem::replace(&mut self.hover, lit) != lit {
            cx.ui.repaint();
        }
        effect
    }

    fn drag_leave(&mut self, cx: &mut Cx<'_, Files, ()>, _drag: &Drag) {
        self.hover = None;
        cx.app.gone(&mut cx.ui);
        cx.ui.repaint();
    }

    fn dropped(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &Drag,
        at: qxtui::Point,
        _effect: DropEffect,
    ) {
        self.hover = None;
        if let Some((_, _, Act::Go(path))) = self.spot(at.x) {
            let path = path.clone();
            cx.app.take_drop(&mut cx.ui, drag, path);
        }
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Files, ()>, _to: qxtui::core::WidgetId) {
        self.hover = None;
        cx.ui.repaint();
    }
}
