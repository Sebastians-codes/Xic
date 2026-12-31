//! One widget for every view of a folder. What is picked, the cursor, the keys, the menu and the
//! scrolling are the same in all of them; a view only places its entries and draws them.

mod columns;
pub use columns::{Held, Pillar, Walk};
mod compact;
mod details;
pub(super) use details::excerpt;
pub use details::{Column, permissions};
mod flow;
pub use flow::{Flow, Line, Lines, Shape};
mod gallery;
pub use gallery::Strip;
mod grid;

pub use grid::STEPS;
#[cfg(test)]
pub use grid::signs;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use qxtui::Rect;
use qxtui::anim::AnimId;
use qxtui::core::canvas::{Canvas, PartState};
use qxtui::core::{Cx, Drag, DropEffect, Flags, Offer, Ui, View, Widget};
use qxtui::render::{Style, width};
use qxtui::terminal::{MouseEvent, MouseKind};
use qxtui::widgets::vscroll::{self, Grab, Point, Track};

pub use grid::{
    draw_folders, file_covers, fitting, folder_covers, has_pictures, is_pictured, large_sign,
    middle, resized, sign_size, want,
};

use super::model::Listing;
use super::paint::ink;
use super::peek::Wish;
use super::places::ShelfKind;
use super::{Files, Tab, rows};
use super::{band, carry};
use crate::preview::Edge;
use crate::read::{Entry, State};
use crate::settings::{FolderView, GridSize, Rows, View as ViewKind};

/// A further view is a variant here, its place in `mode` and `flow`, its painting in
/// `Pane::draw`, and its choice in the View menu and the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Details,
    Grid(GridSize),
    Columns(columns::Place),
    Gallery(Strip),
    /// In a pane of this size.
    Compact(qxtui::Size),
}

impl Mode {
    /// The size of the tiles; `None` where there are none.
    pub fn tiles(self) -> Option<GridSize> {
        match self {
            Mode::Details | Mode::Columns(_) | Mode::Compact(_) => None,
            Mode::Grid(size) => Some(size),
            Mode::Gallery(strip) => strip.tile,
        }
    }

    /// How wide the picture of a tile is; nothing where there are none.
    pub fn tile(self) -> i32 {
        self.tiles().map_or(0, |size| grid::art(size).w)
    }
}

/// How a folder looked at this way is drawn in a pane of this size.
pub fn mode(view: FolderView, size: qxtui::Size, depth: Option<usize>) -> Mode {
    match view.view {
        ViewKind::Grid => Mode::Grid(fitting(view.grid_size, size.w)),
        ViewKind::Columns => Mode::Columns(columns::place(size.w, depth)),
        ViewKind::Gallery => Mode::Gallery(Strip::in_size(size)),
        ViewKind::Compact => Mode::Compact(size),
        _ => Mode::Details,
    }
}

/// How close entries stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spacing {
    /// The rows from one line of the list to the next.
    pub step: i32,
    pub rows: Rows,
}

/// Where the rows of `listing` go.
pub fn flow(listing: &Listing, mode: Mode, spacing: Spacing, width: i32) -> Flow {
    let shape = match mode {
        Mode::Details => details::flow(width, spacing),
        Mode::Grid(size) => grid::flow(size, spacing.rows, width),
        Mode::Columns(place) => columns::flow(place, spacing.step),
        Mode::Compact(size) => compact::flow(listing, size, spacing.rows),
        // one row has no room for headings
        Mode::Gallery(strip) => return strip.shape(spacing.rows).lay([], listing.len()),
    };
    shape.lay(starts(listing), listing.len())
}

fn starts(listing: &Listing) -> impl Iterator<Item = usize> {
    listing.shown.iter().flat_map(|shown| shown.sections().map(|(row, _)| row))
}

/// How far the lines before and after are from the cursor, with `across` entries on a line.
pub fn beside(listing: &Listing, across: usize, down: bool) -> isize {
    let lines = Lines::new(starts(listing), listing.len(), across);
    lines.beside(listing.cursor, down) as isize - listing.cursor as isize
}

/// The cells of a pane this size that its entries scroll through: not the heads over them, the
/// scrollbar or the other columns.
pub fn field(mode: Mode, flow: &Flow, size: qxtui::Size) -> Rect {
    let head = flow.shape.head;
    let (x, right, bottom) = match mode {
        Mode::Columns(place) => (place.x, place.x + place.wide - 1, size.h),
        Mode::Compact(size) => (0, size.w, compact::bar(size.h)),
        Mode::Gallery(_) => (0, size.w, size.h),
        Mode::Details | Mode::Grid(_) => (0, size.w - 1, size.h),
    };
    Rect::new(x, head, (right - x).max(0), (bottom - head).max(0))
}

/// Whether the cell (x, y) of the half looked at, laid out as `flow` is, shows the entry `at`
/// itself: its picture, its sign or its name. What else there is of its room is air.
pub fn holds(app: &Files, mode: Mode, flow: &Flow, at: usize, (x, y): (i32, i32)) -> bool {
    let tab = app.tab();
    let Some(shown) = &tab.listing.shown else { return false };
    let Some(entry) = shown.get(at) else { return false };
    let room = flow.rect(at, tab.listing.offset);
    let wide = width::of_text(&app.name_of(&entry));
    let held = match mode.tiles() {
        Some(size) => return grid::held(size, room, wide, y).contains(&x),
        None => match mode {
            Mode::Details => {
                let depth = shown.is_tree().then(|| shown.depth_of(&entry));
                // the scrollbar's column belongs to no row
                details::held(&app.settings.columns, room.w + 1, depth, wide)
            }
            Mode::Gallery(_) => room.x + 1..room.x + 1 + wide.min(room.w - 2),
            _ => columns::held(room, wide),
        },
    };
    y == room.y && held.contains(&x)
}

/// Names each section that shows above its entries.
fn headings(cx: &View<'_, Files>, canvas: &mut Canvas<'_>, flow: &Flow, offset: i32) {
    let Some(shown) = &cx.app.seen().listing.shown else { return };
    let theme = canvas.theme();
    let sections: Vec<_> = shown.sections().collect();
    for line in flow.showing(offset, canvas.height()) {
        let Line::Head(at) = flow.lines.line(line) else { continue };
        let Some((start, name)) = sections.get(at) else { continue };
        let end = sections.get(at + 1).map_or(shown.len(), |next| next.0);
        let y = flow.y(line, offset);
        let room = (canvas.width() - 3).max(0);
        let wide = width::of_text(name);
        let x = flow.shape.left + 1;
        canvas.text(x, y, name, ink(theme.text, theme.panel_bg));
        canvas.style(x, y, wide, Style::BOLD);
        let count = shown.own_rows(*start..end).to_string();
        if wide + 2 + count.len() as i32 <= room.min(flow.shape.pitch.w - 3) {
            canvas.text(x + wide + 2, y, &count, ink(theme.dim, theme.panel_bg));
        }
    }
}

/// What is said in place of rows, where a tab has none to show.
pub(super) fn note(tab: &Tab) -> Option<String> {
    if let Some(find) = &tab.find {
        let note = match () {
            () if tab.listing.len() > 0 => return None,
            () if find.text.is_empty() => "Type to search below this folder",
            () if !find.done(&tab.listing) => "Searching…",
            () => "Nothing found",
        };
        return Some(note.to_owned());
    }
    if let Some(error) = tab.shelf.as_ref().and_then(|shelf| shelf.failed.as_ref()) {
        return Some(format!("This archive cannot be read: {error}"));
    }
    let shown = tab.listing.shown.as_ref()?;
    let note = match &shown.state {
        State::Failed(error) => return Some(format!("This folder cannot be read: {error}")),
        State::Gone => "This folder is gone",
        State::Ready if shown.is_empty() && shown.filtered > 0 => "Nothing here has that name",
        State::Ready if shown.is_empty() => match tab.shelf.as_ref().map(|shelf| shelf.kind) {
            Some(ShelfKind::Trash) => "The trash is empty",
            Some(ShelfKind::Recent) => "No recent files",
            Some(ShelfKind::Archive) | None => "Empty folder",
        },
        _ => return None,
    };
    Some(note.to_owned())
}

/// Whether it is cut or being dragged.
fn pale(app: &Files, entry: &Entry<'_>) -> bool {
    let shown = app.seen().listing.shown.as_ref();
    shown.is_some_and(|shown| app.is_pale(&shown.path_of(entry)))
}

/// What a drop at a place would go into: the folder of the entry there, or of the column.
struct Target {
    into: PathBuf,
    /// The row of the folder in use that is it.
    row: Option<usize>,
    /// The column and row beside it.
    beside: Option<(usize, usize)>,
}

fn under(app: &Files, size: qxtui::Size, at: qxtui::Point) -> Option<Target> {
    if let Some((column, pillar)) = Pane::beside(app, size, at.x) {
        let row = pillar.row_at(at.y, app.spacing_of(app.tab()).step, size.h).filter(|row| row.2);
        let beside = row.as_ref().map(|row| (column, row.0));
        let into = row.map_or_else(|| pillar.path.to_path_buf(), |row| row.1);
        return Some(Target { into, row: None, beside });
    }
    let row = Pane::index(app, size.w, at.x, at.y)?;
    let shown = app.listing().shown.as_ref()?;
    // among what lies in an unfolded folder is in that folder
    let row = match shown.get(row)?.is_folder() {
        true => row,
        false => shown.row_above(row)?,
    };
    let into = shown.path_of(&shown.get(row)?);
    Some(Target { into, row: Some(row), beside: None })
}

/// What the tiles that show want pictures of.
#[derive(Default)]
pub struct Wanted {
    pictures: Vec<(PathBuf, i128)>,
    edge: Option<Edge>,
    folders: Vec<(PathBuf, i64)>,
    wish: Option<Wish>,
}

#[cfg(test)]
impl Wanted {
    /// The names of the files, and which folders are to show theirs.
    pub fn said(&self) -> String {
        let names = self.pictures.iter().filter_map(|(path, _)| path.file_name());
        format!("{:?} {:?}", names.collect::<Vec<_>>(), self.wish.map(|wish| wish.shown))
    }
}

impl Files {
    /// Asks for what all sides want at once: one asking alone would have the other's given up.
    pub(super) fn ask_pictures(&mut self, ui: &mut Ui<Files>, mut wanted: Wanted) {
        // both may show the same
        if self.tabs[self.current].other.is_some() {
            let (mut pictures, mut folders) = (HashSet::new(), HashSet::new());
            wanted.pictures.retain(|one| pictures.insert(one.clone()));
            wanted.folders.retain(|one| folders.insert(one.clone()));
        }
        let pale = |(path, time): &(PathBuf, i128)| {
            let shows = self.is_pale(path) && self.pictures.of(path).is_some();
            wanted.edge.filter(|_| shows).map(|edge| (path.clone(), *time, edge))
        };
        let pale = wanted.pictures.iter().filter_map(pale).collect();
        self.want_pale(ui, pale);
        match wanted.edge {
            Some(edge) => self.pictures.want(wanted.pictures, edge),
            None => self.pictures.rest(),
        }
        match wanted.wish {
            Some(wish) => self.peeks.want(wanted.folders, wish),
            None => self.peeks.rest(),
        }
    }
}

/// The entries the pointer is over.
#[derive(Clone, Copy)]
struct Under {
    /// The folder that what is dragged would go into.
    into: Option<usize>,
    hover: Option<usize>,
}

pub struct Pane {
    /// The side of the window it is on.
    right: bool,
    hover: Option<usize>,
    /// What is dragged would go into the folder shown.
    whole: bool,
    /// A press that may yet become a drag.
    press: Option<carry::Press>,
    /// The folder that what is dragged over the window would go into.
    over: Option<(usize, PathBuf)>,
    /// The column and row beside the folder in use under the pointer, and under a drag.
    beside: Option<(usize, usize)>,
    over_beside: Option<(usize, usize)>,
    /// The scrollbar's thumb is held.
    grab: Option<Grab>,
    /// A box was drawn since the press: until the button is let go nothing else comes of it,
    /// also where the box was called off.
    drew: bool,
    /// Scrolls on while a box is drawn over an edge.
    creep: Option<AnimId>,
    width: i32,
}

impl Pane {
    pub fn on(right: bool) -> Pane {
        Pane {
            right,
            hover: None,
            over: None,
            beside: None,
            over_beside: None,
            whole: false,
            press: None,
            grab: None,
            drew: false,
            creep: None,
            width: 0,
        }
    }

    /// The entry at a place in the pane; `None` also while that shows a folder that was left.
    pub(super) fn index(app: &Files, width: i32, x: i32, y: i32) -> Option<usize> {
        if app.stays() {
            return None;
        }
        let tab = app.tab();
        let flow = flow(&tab.listing, tab.mode_in(width), app.spacing_of(tab), width);
        flow.at(x, y, tab.listing.offset)
    }

    /// The row of the folder that a drop would go into.
    #[cfg(test)]
    pub(super) fn into(&self) -> Option<usize> {
        self.over.as_ref().map(|over| over.0)
    }

    /// The folder whose mark for folding is at a place in the pane, and whether it is unfolded.
    fn fold_mark(app: &Files, width: i32, x: i32, y: i32) -> Option<(usize, bool)> {
        let at = Pane::index(app, width, x, y)?;
        let shown = app.listing().shown.as_ref()?;
        let entry = shown.get(at)?;
        let open = shown.unfolded(&entry)?;
        let mark = details::mark_x(&app.settings.columns, width, shown.depth_of(&entry));
        // a cell to either side as well: one alone is hard to hit
        (mark - 1..mark + 2).contains(&x).then_some((at, open))
    }

    /// The column beside the folder in use that lies at `x`.
    fn beside(app: &Files, size: qxtui::Size, x: i32) -> Option<(usize, &Pillar)> {
        let tab = app.tab();
        let Mode::Columns(place) = tab.mode_in(size.w) else { return None };
        if app.stays() {
            return None;
        }
        let lies = |pillar: &Pillar| {
            let area = pillar.area(place, size.w, size.h);
            x >= area.x && x < area.right()
        };
        let mut pillars = tab.walk.iter().map(|held| &held.pillar).enumerate();
        pillars.find(|(_, pillar)| lies(pillar))
    }

    /// The mouse over a folder that was left: what is under it is about to change, so nothing
    /// done there counts.
    fn passing(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        cx.app.drop_band();
        event.kind == MouseKind::Release && self.grab.take().is_some()
    }
}

impl Widget<Files> for Pane {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags {
            clickable: true,
            captures_mouse: true,
            takes_right_button: true,
            as_painted: true,
            ..Flags::default()
        }
    }

    fn prepare(&mut self, cx: &mut Cx<'_, Files, ()>) {
        cx.app.fit_halves(&mut cx.ui);
        cx.app.arrange(&mut cx.ui);
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        cx.app.look_at_side(self.right);
        self.draw(cx, canvas);
        cx.app.aside.set(false);
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        cx.app.look_at_side(self.right);
        let taken = self.pointed(cx, event);
        cx.app.aside.set(false);
        taken
    }

    fn click(&mut self, cx: &mut Cx<'_, Files, ()>, at: qxtui::Point) {
        let Some(press) = self.press.take() else { return };
        cx.app.look_at_side(self.right);
        let found = Pane::index(cx.app, self.width, at.x, at.y);
        cx.app.aside.set(false);
        cx.app.clicked(&mut cx.ui, press, found);
    }

    fn tick(&mut self, cx: &mut Cx<'_, Files, ()>, _key: u32, _cycle: i64) {
        if !cx.app.band_creeps(&mut cx.ui)
            && let Some(creep) = self.creep.take()
        {
            cx.ui.cancel(creep);
        }
    }

    fn drag_moved(&mut self, cx: &mut Cx<'_, Files, ()>, drag: &Drag) {
        cx.app.carried_moved(&mut cx.ui, drag);
    }

    fn drag_ended(&mut self, cx: &mut Cx<'_, Files, ()>, _drag: &Drag, _effect: DropEffect) {
        cx.app.carried_ended(&mut cx.ui);
    }

    fn double_click(&mut self, cx: &mut Cx<'_, Files, ()>, at: qxtui::Point) {
        let two = cx.app.settings.clicks == crate::settings::Clicks::Two;
        // the press before it took this side into use
        let on = Pane::index(cx.app, self.width, at.x, at.y).is_some()
            && Pane::fold_mark(cx.app, self.width, at.x, at.y).is_none();
        if two && at.x < self.width - 1 && on {
            cx.app.enter(&mut cx.ui);
        }
    }

    fn click_element(&self, cx: &View<'_, Files>, at: qxtui::Point) -> u64 {
        cx.app.look_at_side(self.right);
        let found = Pane::index(cx.app, self.width, at.x, at.y).map_or(u64::MAX, |at| at as u64);
        cx.app.aside.set(false);
        found
    }

    fn hover_item(&self, cx: &View<'_, Files>, x: i32, y: i32) -> Option<u64> {
        let rect = cx.rect();
        cx.app.look_at_side(self.right);
        let found = Pane::index(cx.app, self.width, x - rect.x, y - rect.y);
        cx.app.aside.set(false);
        found.map(|at| at as u64)
    }

    fn tooltip(&self, cx: &View<'_, Files>, item: u64) -> Option<String> {
        cx.app.look_at_side(self.right);
        let hint = usize::try_from(item).ok().and_then(|at| cx.app.hit_hint(at, self.width));
        cx.app.aside.set(false);
        hint
    }

    // a hint over a hit must not cover the name it is about
    fn hover_rect(&self, cx: &View<'_, Files>, item: u64) -> Option<Rect> {
        let at = usize::try_from(item).ok()?;
        cx.app.look_at_side(self.right);
        let tab = cx.app.tab();
        let flow = flow(&tab.listing, tab.mode_in(self.width), cx.app.spacing_of(tab), self.width);
        let tile = flow.rect(at, tab.listing.offset);
        cx.app.aside.set(false);
        let pane = cx.rect();
        Some(Rect::new(pane.x + tile.x, pane.y + tile.y, tile.w, tile.h))
    }

    fn drag_over(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &mut Drag,
        at: qxtui::Point,
    ) -> DropEffect {
        // a drop nobody can place goes to the folder in use
        let placed = drag.offer().is_none_or(Offer::is_placed);
        if placed {
            cx.app.look_at_side(self.right);
        }
        let rect = cx.ui.rect();
        let size = qxtui::Size::new(rect.w, rect.h);
        let under = under(cx.app, size, at).filter(|_| placed);
        let into = match &under {
            Some(under) => under.into.clone(),
            None => cx.app.tab().folder.path().to_owned(),
        };
        // beside search results lies no folder of theirs
        let beside_results = under.is_none() && cx.app.tab().find.is_some();
        // where a folder is taken the pointer is over that folder, which is no refusal yet
        let own = under.is_some() && cx.app.taken.holds(&into);
        let effect = match beside_results && drag.offer().is_none() || own {
            true => DropEffect::None,
            false => cx.app.drop_answer(drag, &into),
        };
        let takes = effect != DropEffect::None;
        let beside = under.as_ref().filter(|_| takes).and_then(|under| under.beside);
        let row = under.as_ref().filter(|_| takes).and_then(|under| under.row);
        drag.makes_way |= row.is_some() || beside.is_some();
        let whole = placed && takes && under.is_none();
        let over = row.map(|row| (row, into.clone()));
        if takes {
            let opens = row.or(beside.map(|beside| beside.1)).map(|_| Some(self.right));
            *cx.app.spot.borrow_mut() = Some(carry::Spot { into, opens, marks: false });
        }
        cx.app.aside.set(false);
        cx.app.coming(&mut cx.ui, drag, effect);
        self.comes_over(cx, over, whole);
        if std::mem::replace(&mut self.over_beside, beside) != beside {
            cx.ui.repaint();
        }
        effect
    }

    fn drag_leave(&mut self, cx: &mut Cx<'_, Files, ()>, _drag: &Drag) {
        cx.app.gone(&mut cx.ui);
        self.comes_over(cx, None, false);
        if self.over_beside.take().is_some() {
            cx.ui.repaint();
        }
    }

    fn dropped(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &Drag,
        at: qxtui::Point,
        _effect: DropEffect,
    ) {
        let placed = drag.offer().is_none_or(Offer::is_placed);
        if placed {
            cx.app.look_at_side(self.right);
        }
        let rect = cx.ui.rect();
        let found = under(cx.app, qxtui::Size::new(rect.w, rect.h), at).filter(|_| placed);
        let into = match found {
            Some(under) => under.into,
            None => cx.app.tab().folder.path().to_owned(),
        };
        cx.app.aside.set(false);
        cx.app.take_drop(&mut cx.ui, drag, into);
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Files, ()>, _to: qxtui::core::WidgetId) {
        (self.hover, self.beside) = (None, None);
        cx.ui.repaint();
    }
}

impl Pane {
    /// What is dragged would go into the folder `over` it is over, or into the `whole` shown.
    fn comes_over(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        over: Option<(usize, PathBuf)>,
        whole: bool,
    ) {
        if self.over == over && self.whole == whole {
            return;
        }
        fn path(over: &Option<(usize, PathBuf)>) -> Option<&Path> {
            over.as_ref().map(|(_, path)| path.as_path())
        }
        cx.app.open_under(&mut cx.ui, path(&self.over), path(&over));
        (self.over, self.whole) = (over, whole);
        cx.ui.repaint();
    }

    fn draw(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        self.width = canvas.width();
        canvas.fill(theme.panel_bg);
        let seen = cx.app.seen();
        let size = qxtui::Size::new(canvas.width(), canvas.height());
        let (listing, mode) = (seen.listing, mode(seen.view, size, seen.depth));
        let flow = flow(listing, mode, seen.spacing, canvas.width());
        let view = flow.scroll(listing.offset, canvas.height());
        if let Some(note) = cx.app.note() {
            canvas.text_centered(canvas.height() / 2, &note, ink(theme.dim, theme.panel_bg));
        }
        let head = flow.shape.head;
        let height = (canvas.height() - head).max(0);
        let (left, bar) = match mode {
            Mode::Columns(place) => (place.x, place.x + place.wide - 1),
            _ => (0, canvas.width() - 1),
        };
        let sideways = flow.shape.sideways.is_some();
        if !sideways {
            let rows = Rect::new(left, head, bar - left, height);
            canvas.scrolls(rows, flow.scrolled(view.offset));
        }
        let boxed = cx.app.band_shown(size);
        if let Some(boxed) = boxed {
            band::lay(canvas, boxed);
        }
        let shown = flow.shown(view.offset, canvas.height());
        let under = Under {
            into: self.over.as_ref().map(|over| over.0),
            hover: self.hover.filter(|_| cx.hovered()),
        };
        match mode {
            Mode::Details => details::paint(cx, canvas, &flow, shown, under),
            Mode::Grid(size) => grid::paint(cx, canvas, size, &flow, shown, (under, true)),
            Mode::Gallery(strip) => gallery::paint(cx, canvas, strip, &flow, shown, under),
            Mode::Columns(place) => {
                let over = self.over_beside.map(|place| (place, true));
                let hover = self.beside.filter(|_| cx.hovered()).map(|place| (place, false));
                columns::paint(cx, canvas, place, &flow, shown, under, over.or(hover));
            }
            Mode::Compact(_) => {
                compact::paint(cx, canvas, &flow, shown, under);
                compact::draw_bar(canvas, view);
            }
        }
        headings(cx, canvas, &flow, view.offset);
        if let Some(boxed) = boxed {
            band::draw(canvas, boxed);
        }
        // the folder shown is what a drop would go into: an edge in the accent says so
        if self.whole {
            for y in head..canvas.height() {
                canvas.text(left, y, "▎", ink(theme.accent, theme.panel_bg));
            }
        }
        // a column's line stands where nothing scrolls
        if sideways || matches!(mode, Mode::Columns(_)) && view.total <= view.visible {
            return;
        }
        vscroll::draw(
            canvas,
            bar,
            Track { top: head, height },
            view,
            theme.dim,
            theme.faint,
            theme.scrollbar,
            PartState::default(),
        );
    }

    fn pointed(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        let rect = cx.ui.rect();
        let (x, y) = (event.x - rect.x, event.y - rect.y);
        if cx.app.stays() {
            return self.passing(cx, event);
        }
        let tab = cx.app.tab();
        let mode = tab.mode_in(rect.w);
        let flow = flow(&tab.listing, mode, cx.app.spacing_of(tab), rect.w);
        let bar = match mode {
            Mode::Columns(place) => place.x + place.wide - 1,
            _ => rect.w - 1,
        };
        if event.kind == MouseKind::Press {
            self.drew = false;
            cx.app.end_band(&mut cx.ui);
        }
        if self.grab.is_none() && self.press.is_none() && cx.app.band.is_none() {
            let size = qxtui::Size::new(rect.w, rect.h);
            if let Some((column, _)) = Pane::beside(cx.app, size, x) {
                return self.pointed_beside(cx, event, column, y);
            }
            self.beside = None;
        }
        let scroll = |app: &mut Files, to| app.listing_mut().scroll_to(&flow, rect.h, to);
        let head = flow.shape.head;
        let view = flow.scroll(cx.app.listing().offset, rect.h);
        // no bar stands beside a row that goes sideways, and columns have theirs below them
        let (on_bar, track, at, pixel, cell) = match mode {
            Mode::Compact(size) => {
                let on = y == compact::bar(size.h);
                (on, compact::track(rect), event.x, event.px, cx.ui.cell_pixels().w)
            }
            _ => {
                let on = x == bar && flow.shape.sideways.is_none();
                let track = Track { top: rect.y + head, height: rect.h - head };
                (on, track, event.y, event.py, cx.ui.cell_pixels().h)
            }
        };
        let point = Point { y: at, pixel: (pixel >= 0).then_some(pixel) };
        // a row of tiles or a column of names is as far as several rows of a list
        let wheel = if matches!(mode, Mode::Grid(_) | Mode::Compact(_)) { 1 } else { 3 };
        let kind = match event.kind {
            MouseKind::WheelLeft if flow.shape.sideways.is_some() => MouseKind::WheelUp,
            MouseKind::WheelRight if flow.shape.sideways.is_some() => MouseKind::WheelDown,
            kind => kind,
        };
        match kind {
            MouseKind::WheelUp => scroll(cx.app, view.offset - wheel),
            MouseKind::WheelDown => scroll(cx.app, view.offset + wheel),
            MouseKind::Release => {
                let drew = std::mem::take(&mut self.drew);
                return self.grab.take().is_some() | cx.app.band_let_go(&mut cx.ui) | drew;
            }
            MouseKind::Motion if event.button == 0 && cx.app.band.is_some() => {
                if cx.app.band_moved(&mut cx.ui, event) {
                    (self.press, self.hover, self.drew) = (None, None, true);
                    if self.creep.is_none() && cx.app.band_pulls(&cx.ui) {
                        self.creep = Some(cx.ui.every(0, band::STEP));
                    }
                }
                return true;
            }
            MouseKind::Motion if event.button == 0 && self.drew => return true,
            MouseKind::Motion if event.button == 0 && self.press.is_some() => {
                let me = cx.ui.me();
                if self
                    .press
                    .as_ref()
                    .is_some_and(|press| cx.app.carry(&mut cx.ui, me, press, event))
                {
                    self.press = None;
                    self.hover = None;
                }
                return true;
            }
            MouseKind::Motion => match self.grab {
                Some(grab) => {
                    let offset = track.drag(point, cell, grab, view);
                    scroll(cx.app, offset);
                }
                None => {
                    let at = Pane::index(cx.app, rect.w, x, y);
                    if at.is_some() {
                        cx.app.expect_drag(&mut cx.ui);
                    }
                    return std::mem::replace(&mut self.hover, at) != at;
                }
            },
            MouseKind::Press if y < head && matches!(mode, Mode::Details) => match event.button {
                0 => {
                    let sort = details::column(&cx.app.settings.columns, rect.w, x);
                    cx.app.sort_by(sort);
                }
                2 => cx.app.column_menu(&mut cx.ui, qxtui::Point::new(event.x, event.y)),
                _ => return false,
            },
            MouseKind::Press if on_bar && view.total > view.visible => {
                let grab = track.grab(point, cell, view);
                self.grab = Some(grab);
                scroll(cx.app, track.drag(point, cell, grab, view));
            }
            MouseKind::Press
                if let Some((at, open)) = Pane::fold_mark(cx.app, rect.w, x, y)
                    && event.button == 0 =>
            {
                cx.app.fold(at, !open);
            }
            MouseKind::Press => {
                let at = Pane::index(cx.app, rect.w, x, y);
                self.press = cx.app.may_carry(event, at);
                let boxes = cx.app.expect_band(&cx.ui, event, at);
                if self.press.is_some() && boxes.is_none() {
                    cx.app.expect_drag(&mut cx.ui);
                }
                let waits = self.press.as_ref().is_some_and(carry::Press::holds_back)
                    || boxes == Some(true);
                if !waits && !rows::press(cx, event, at) {
                    return false;
                }
            }
            _ => return false,
        }
        cx.app.aside.set(false);
        // the wheel moved what lies under the pointer
        cx.app.band_anew(&mut cx.ui);
        cx.app.changed(&mut cx.ui);
        true
    }

    /// The mouse over a column beside the folder in use.
    fn pointed_beside(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        event: &MouseEvent,
        column: usize,
        y: i32,
    ) -> bool {
        let height = cx.ui.rect().h;
        let step = cx.app.spacing_of(cx.app.tab()).step;
        let pillar = &mut cx.app.tab_mut().walk[column].pillar;
        let found = pillar.row_at(y, step, height);
        match event.kind {
            MouseKind::WheelUp => pillar.wheel(-3, step, height),
            MouseKind::WheelDown => pillar.wheel(3, step, height),
            MouseKind::Motion => {
                self.hover = None;
                let at = found.map(|row| (column, row.0));
                return std::mem::replace(&mut self.beside, at) != at;
            }
            MouseKind::Press => {
                let folder = pillar.path.to_path_buf();
                match (event.button, found) {
                    (8, _) => cx.app.back(&mut cx.ui),
                    (9, _) => cx.app.forward(&mut cx.ui),
                    (0, Some((_, path, is_folder))) => {
                        self.press = Some(cx.app.may_carry_beside(event, path, is_folder));
                    }
                    (0, None) => cx.app.open(&mut cx.ui, folder),
                    (button, Some((_, path, is_folder))) => {
                        cx.app.go_beside(&mut cx.ui, &path);
                        if button == 1 && is_folder {
                            cx.app.middle(&mut cx.ui);
                        } else if button == 2 {
                            cx.app.menu_once_there(path, qxtui::Point::new(event.x, event.y));
                        }
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        cx.app.aside.set(false);
        cx.app.changed(&mut cx.ui);
        true
    }
}
