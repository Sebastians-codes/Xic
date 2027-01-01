//! Places, drives and network folders, down the left.

use std::path::PathBuf;

use desk::shade;
use qxtui::Color;
use qxtui::Rect;
use qxtui::core::MenuItem;
use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Drag, DragData, DropEffect, Flags, View, Widget};
use qxtui::render::{Style, width};
use qxtui::terminal::{MouseEvent, MouseKind, PointerShape};

use super::carry;
use super::paint::{ink, row_colors, target_colors};
use super::places::Act;
use super::{Files, Msg, format};
use crate::desktop::drives::{DriveKind, Usage, Volume};

/// What a place is, and so what can be done with it.
#[derive(Clone, Debug)]
pub enum Role {
    Folder,
    Trash,
    Recent,
    /// A bookmark, by its address.
    Mark(String),
    Drive(Box<Volume>),
    /// A network folder.
    Share,
    /// The way to another network folder.
    Connect,
}

/// The colour of a place's sign in the theme there is when it is painted.
pub type Tint = fn(&Theme) -> Color;

/// That of most of them.
pub const QUIET: Tint = |theme| theme.dim;

#[derive(Clone)]
pub enum Item {
    Head(&'static str),
    Place {
        name: String,
        path: PathBuf,
        sign: Sign,
        /// Shown where the cell is too small for the sign.
        letter: &'static str,
        tint: Tint,
        /// How full the drive is, of 100, and the bytes that are free.
        full: Option<(u8, u64)>,
        role: Role,
    },
    Gap,
}

#[derive(Default)]
pub struct Sidebar {
    hover: Option<usize>,
    /// The first row in view, where there are more than the window holds.
    top: i32,
    /// The place that what is dragged over the window would go into.
    over: Option<usize>,
    /// A bookmark pressed, which may be dragged up or down.
    armed: Option<(String, String, (i32, i32))>,
    /// The row under which what is dragged would be put among the bookmarks.
    line: Option<i32>,
    /// A folder is carried over the list while there is no bookmark yet.
    offering: bool,
}

/// A bookmark of the sidebar being dragged, by its address.
struct Marked(String);

/// Where among the bookmarks something would be put.
#[derive(Debug, PartialEq)]
struct Slot {
    /// The row the line is drawn under, counted from the list's first.
    under: i32,
    /// The bookmark it would come ahead of; `None`: it would be the last.
    before: Option<String>,
}

/// The slot a drag over row `y` means. `part` says how far down its cell the pointer is,
/// where that is known; `moving` is the bookmark dragged, if it is one.
fn slot_at(items: &[Item], y: i32, part: Option<f32>, moving: Option<&str>) -> Option<Slot> {
    let Some(start) = bookmarks_head(items) else {
        // none yet: the blank row under the user's own places is where the first goes
        let at = items.iter().position(|item| matches!(item, Item::Gap))?;
        let under = rows(&items[..at]);
        return (y == under && moving.is_none()).then_some(Slot { under, before: None });
    };
    let head = rows(&items[..start]);
    let rest = items[start + 1..].iter();
    let marks: Vec<&str> = rest
        .map_while(|item| match item {
            Item::Place { role: Role::Mark(address), .. } => Some(address.as_str()),
            _ => None,
        })
        .collect();
    let count = marks.len() as i32;
    let row = y - head - 1;
    let slot = match () {
        () if row == -1 => 0,
        // the blank row that ends the section
        () if row == count => count,
        () if row < 0 || row > count => return None,
        () => match (part, moving.and_then(|a| marks.iter().position(|m| *m == a))) {
            (Some(part), Some(_)) => row + i32::from(part >= 0.5),
            // the middle of a row is the folder itself
            (Some(part), None) if part < 0.25 => row,
            (Some(part), None) if part >= 0.75 => row + 1,
            (None, Some(from)) => row + i32::from(row > from as i32),
            _ => return None,
        },
    };
    let before = marks.get(slot as usize).map(|&address| address.to_owned());
    Some(Slot { under: head + slot, before })
}

fn bookmarks_head(items: &[Item]) -> Option<usize> {
    items.iter().position(|item| matches!(item, Item::Head(title) if *title == "BOOKMARKS"))
}

impl Sidebar {
    fn slot(&self, cx: &Cx<'_, Files, ()>, drag: &Drag, at: qxtui::Point) -> Option<Slot> {
        let high = cx.ui.cell_pixels().h;
        let part = drag
            .pixel()
            .filter(|_| high > 0)
            .map(|pixel| (pixel.y - drag.at().y * high) as f32 / high as f32);
        let moving = drag.payload().downcast_ref::<Marked>().map(|marked| marked.0.as_str());
        slot_at(&cx.app.places, at.y + self.top, part, moving)
    }

    /// Draws the line where a drop would put something, or takes it away.
    fn point(&mut self, cx: &mut Cx<'_, Files, ()>, under: Option<i32>) {
        if std::mem::replace(&mut self.line, under) != under {
            cx.ui.repaint();
        }
    }
}

impl Widget<Files> for Sidebar {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, captures_mouse: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        canvas.fill(theme.panel_bg);
        let width = canvas.width();
        self.top = self.top.min((rows(&cx.app.places) - canvas.height()).max(0));
        let mut y = -self.top;
        for (at, item) in cx.app.places.iter().enumerate() {
            match item {
                Item::Gap => {}
                Item::Head(title) => {
                    canvas.text(1, y, title, ink(theme.dim, theme.panel_bg));
                }
                Item::Place { name, path, sign, letter, tint, full, role } => {
                    let current =
                        *path == cx.app.seen_in_use().path && !matches!(role, Role::Connect);
                    // a drive that is not mounted has nothing to show yet
                    let away = matches!(role, Role::Drive(v) if v.mounted.is_none());
                    let into = self.over == Some(at);
                    let hover = into || cx.hovered() && self.hover == Some(at);
                    let (fg, lit) = match into {
                        true => target_colors(theme),
                        false => row_colors(canvas, current),
                    };
                    let bg = if current || hover { lit } else { theme.panel_bg };
                    let band = Rect::new(0, y, width, 1);
                    if current || hover {
                        let state =
                            PartState { current, hover, focus: true, ..PartState::default() };
                        canvas.part(Part::Row(bg), band, state);
                        canvas.fill_rect(band, bg);
                    }
                    let fg = if away && !current { theme.dim } else { fg };
                    let tint = match () {
                        () if current => fg,
                        () if away => theme.faint,
                        () => tint(theme),
                    };
                    let mark = Part::Mark { sign: *sign, ink: tint, ground: bg };
                    canvas.part(mark, Rect::new(2, y, 2, 1), PartState::default());
                    canvas.text(2, y, letter, ink(tint, bg));
                    let free = full.map(|(_, free)| format!("{} free", format::size(free)));
                    let free = free.unwrap_or_default();
                    // only where it leaves the name its room
                    let said = width::of_text(&free);
                    let fits = said > 0 && 5 + width::of_text(name) + 2 + said < width;
                    let room = if fits { width - 8 - said } else { width - 6 };
                    let wrote = canvas.text_fit(5, y, room, name, ink(fg, bg));
                    if into {
                        canvas.style(5, y, wrote, Style::BOLD);
                    }
                    if fits {
                        canvas.text(width - 1 - said, y, &free, ink(theme.dim, bg));
                    }
                    if let Some((full, _)) = *full {
                        y += 1;
                        let columns = (width - 7).max(0);
                        let mut filled = columns * 16 * i32::from(full.min(100)) / 100;
                        // a drive with room left must not look full
                        if full < 100 {
                            filled = filled.min((columns - 1).max(0) * 16);
                        }
                        let fill = if full >= 90 { theme.danger } else { shade::level(theme) };
                        let meter = Part::Meter {
                            ground: theme.panel_bg,
                            empty: theme.faint,
                            fill,
                            filled,
                        };
                        canvas.part(meter, Rect::new(5, y, columns, 1), PartState::default());
                        for x in 0..columns {
                            let tint = if x * 16 < filled { fill } else { theme.faint };
                            // a half block, where no shape is drawn over it
                            let bar = if canvas.has_shapes() { "▁" } else { "▄" };
                            canvas.text(5 + x, y, bar, ink(tint, theme.panel_bg));
                        }
                    }
                }
            }
            y += 1;
        }
        if self.offering
            && let Some(at) = cx.app.places.iter().position(|item| matches!(item, Item::Gap))
        {
            let y = rows(&cx.app.places[..at]) - self.top;
            canvas.text(1, y, "BOOKMARKS", ink(theme.dim, theme.panel_bg));
        }
        // under the row, so that the names stay readable and nothing moves to make room
        if let Some(under) = self.line {
            let y = under - self.top;
            for x in 0..width {
                if let Some(cell) = canvas.cell(x, y)
                    && cell.ch() == ' '
                {
                    cell.fg = theme.accent;
                }
            }
            canvas.style(0, y, width, Style::UNDERLINE);
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Files, ()>, event: &MouseEvent) -> bool {
        let y = event.y - cx.ui.rect().y + self.top;
        match event.kind {
            MouseKind::Press if event.button == 0 => {
                let pressed = item_at(&cx.app.places, y).map(|at| &cx.app.places[at]);
                self.armed = match pressed {
                    Some(Item::Place { name, role: Role::Mark(address), .. }) => {
                        Some((address.clone(), name.clone(), (event.x, event.y)))
                    }
                    _ => None,
                };
                return false;
            }
            MouseKind::Release => self.armed = None,
            MouseKind::Motion if event.button == 0 => {
                if let Some((address, label, _)) =
                    self.armed.take_if(|(.., from)| *from != (event.x, event.y))
                {
                    let payload = Box::new(Marked(address));
                    let data =
                        DragData { payload, label, count: 1, lift: None, ..DragData::default() };
                    let me = cx.ui.me();
                    cx.ui.begin_drag(me, data, qxtui::Point::new(event.x, event.y));
                    return true;
                }
            }
            _ => {}
        }
        let step = match event.kind {
            MouseKind::WheelUp => -3,
            MouseKind::WheelDown => 3,
            MouseKind::Motion => 0,
            _ => return false,
        };
        let rect = cx.ui.rect();
        let most = (rows(&cx.app.places) - rect.h).max(0);
        let top = (self.top + step).clamp(0, most);
        let scrolled = std::mem::replace(&mut self.top, top) != top;
        if scrolled {
            cx.ui.repaint();
        }
        let at = item_at(&cx.app.places, event.y - rect.y + self.top);
        std::mem::replace(&mut self.hover, at) != at || step != 0
    }

    fn pointer_shape(&self, cx: &View<'_, Files>, at: qxtui::Point) -> Option<PointerShape> {
        let at = item_at(&cx.app.places, at.y - cx.rect().y + self.top)?;
        matches!(cx.app.places[at], Item::Place { .. }).then_some(PointerShape::Hand)
    }

    fn menu(&self, cx: &View<'_, Files>, at: qxtui::Point) -> Vec<MenuItem<Msg>> {
        match item_at(&cx.app.places, at.y + self.top).map(|at| &cx.app.places[at]) {
            Some(Item::Place { path, role, .. }) => cx.app.place_menu(path, role),
            _ => Vec::new(),
        }
    }

    fn click(&mut self, cx: &mut Cx<'_, Files, ()>, at: qxtui::Point) {
        let Some((at, row)) = row_at(&cx.app.places, at.y + self.top) else { return };
        if let Item::Place { path, role, .. } = &cx.app.places[at] {
            let path = path.clone();
            match role {
                Role::Connect => cx.app.side(&mut cx.ui, Act::AskAddress),
                Role::Drive(volume) if volume.mounted.is_none() => {
                    let device = volume.device.clone();
                    cx.app.mount(&mut cx.ui, device);
                }
                // the second row is how full a drive is, and leads to what fills it
                _ if row == 1 => cx.app.show_usage(&mut cx.ui, path),
                _ => cx.app.open(&mut cx.ui, path),
            }
            cx.app.changed(&mut cx.ui);
        }
    }

    fn drag_over(
        &mut self,
        cx: &mut Cx<'_, Files, ()>,
        drag: &mut Drag,
        at: qxtui::Point,
    ) -> DropEffect {
        // where it was let go nobody says: it is taken, and no place is meant
        if drag.offer().is_some_and(|offer| !offer.is_placed()) {
            let into = cx.app.tab().folder.path().to_owned();
            return cx.app.drop_effect(drag, &into);
        }
        let slot = self.slot(cx, drag, at);
        if drag.payload().downcast_ref::<Marked>().is_some() {
            self.point(cx, slot.as_ref().map(|slot| slot.under));
            return slot.map_or(DropEffect::None, |_| DropEffect::Move);
        }
        let carried = drag.payload().downcast_ref::<carry::Carried>();
        let folders = carried.and_then(|carried| carried.only_folders());
        let unmarked = folders.is_some() && bookmarks_head(&cx.app.places).is_none();
        if let Some((slot, first)) = slot.zip(folders.and_then(<[_]>::first)) {
            let spot = carry::Spot { into: first.clone(), opens: None, marks: true };
            *cx.app.spot.borrow_mut() = Some(spot);
            (self.over, self.offering) = (None, unmarked);
            self.point(cx, Some(slot.under));
            cx.ui.repaint();
            return DropEffect::Link;
        }
        self.point(cx, None);
        let over = item_at(&cx.app.places, at.y + self.top);
        // the list of recent files takes none, and is one to say so
        let over = over.and_then(|at| match &cx.app.places[at] {
            Item::Place { path, role: Role::Recent, .. } => Some((at, path.clone())),
            item @ Item::Place { path, .. } if holds(item) => Some((at, path.clone())),
            _ => None,
        });
        let effect =
            over.as_ref().map_or(DropEffect::None, |(_, path)| cx.app.drop_answer(drag, path));
        let over = over.filter(|_| effect != DropEffect::None);
        drag.makes_way |= over.is_some();
        if let Some((_, into)) = &over {
            let spot = carry::Spot { into: into.clone(), opens: None, marks: false };
            *cx.app.spot.borrow_mut() = Some(spot);
        }
        cx.app.coming(&mut cx.ui, drag, effect);
        let over = over.map(|over| over.0);
        // only a drag that is taken is sure to be heard leaving
        let offering = unmarked && effect != DropEffect::None;
        let offered = std::mem::replace(&mut self.offering, offering) != offering;
        if std::mem::replace(&mut self.over, over) != over || offered {
            cx.ui.repaint();
        }
        effect
    }

    fn drag_leave(&mut self, cx: &mut Cx<'_, Files, ()>, _drag: &Drag) {
        (self.over, self.line, self.offering) = (None, None, false);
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
        if drag.offer().is_some_and(|offer| !offer.is_placed()) {
            let into = cx.app.tab().folder.path().to_owned();
            return cx.app.take_drop(&mut cx.ui, drag, into);
        }
        let slot = self.slot(cx, drag, at);
        self.offering = false;
        if let Some(marked) = drag.payload().downcast_ref::<Marked>() {
            if let Some(slot) = slot {
                let address = std::slice::from_ref(&marked.0);
                cx.app.move_marks(&mut cx.ui, address, slot.before.as_deref());
            }
            return;
        }
        let carried = drag.payload().downcast_ref::<carry::Carried>();
        if let Some((folders, slot)) = carried.and_then(|c| c.only_folders()).zip(slot) {
            return cx.app.mark_at(&mut cx.ui, folders, slot.before.as_deref());
        }
        let Some(at) = item_at(&cx.app.places, at.y + self.top) else { return };
        if let Item::Place { path, .. } = &cx.app.places[at]
            && holds(&cx.app.places[at])
        {
            let path = path.clone();
            cx.app.take_drop(&mut cx.ui, drag, path);
        }
    }

    fn pointer_left(&mut self, cx: &mut Cx<'_, Files, ()>, _to: qxtui::core::WidgetId) {
        self.hover = None;
        cx.ui.repaint();
    }
}

impl Files {
    /// Makes the sidebar of what is known now.
    pub(super) fn arrange_places(&mut self) {
        let mut items = self.own.clone();
        let mut section = |title, found: Vec<Item>| {
            if !found.is_empty() {
                items.extend([Item::Gap, Item::Head(title)]);
                items.extend(found);
            }
        };
        let place = |name, path, (sign, letter): (Sign, &'static str), role| {
            let (tint, full) = (QUIET, None);
            Item::Place { name, path, sign, letter, tint, full, role }
        };
        let marks = self.marks.iter().filter_map(|mark| {
            let path = mark.path()?;
            let own = || path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let name = mark.label.clone().unwrap_or_else(own);
            Some(place(name, path, (Sign::Folder, "■"), Role::Mark(mark.uri.clone())))
        });
        section("BOOKMARKS", marks.collect());
        section("DEVICES", self.drives.iter().filter_map(device).collect());
        let shares = self.shares.iter().map(|share| {
            let look = (Sign::Server, "⇄");
            place(share.name.clone(), share.path.clone(), look, Role::Share)
        });
        let connect = "Connect to server…".to_owned();
        let connect = place(connect, PathBuf::new(), (Sign::Plus, "+"), Role::Connect);
        section("NETWORK", shares.chain([connect]).collect());
        self.places = items;
    }
}

fn device((volume, usage): &(Volume, Option<Usage>)) -> Option<Item> {
    let mounted = volume.mounted.as_deref();
    // where the system starts from is nobody's device to browse
    if mounted.is_some_and(|at| at.starts_with("/boot") || at.starts_with("/efi")) {
        return None;
    }
    let full = usage.filter(|u| u.total > 0).map(|u| {
        let used = u.total.saturating_sub(u.available);
        ((used.saturating_mul(100) / u.total) as u8, u.available)
    });
    let root = mounted.is_some_and(|at| at.as_os_str() == "/");
    let name = if root { "System".to_owned() } else { volume.name.clone() };
    let (sign, letter) = match volume.kind {
        DriveKind::Internal => (Sign::Drive, "▤"),
        DriveKind::Removable => (Sign::Usb, "↑"),
        DriveKind::Optical => (Sign::Drive, "↑"),
    };
    let path = mounted.unwrap_or(&volume.device).to_path_buf();
    let tint = QUIET;
    let role = Role::Drive(Box::new(volume.clone()));
    Some(Item::Place { name, path, sign, letter, tint, full, role })
}

fn rows(items: &[Item]) -> i32 {
    items.iter().map(height).sum()
}

/// A drive takes two rows, its name and how full it is.
fn height(item: &Item) -> i32 {
    match item {
        Item::Place { full: Some(_), .. } => 2,
        _ => 1,
    }
}

/// Whether a place is a folder that files can be put into.
fn holds(item: &Item) -> bool {
    match item {
        Item::Place { role: Role::Recent | Role::Connect, .. } => false,
        Item::Place { role: Role::Drive(volume), .. } => volume.mounted.is_some(),
        Item::Place { .. } => true,
        Item::Head(_) | Item::Gap => false,
    }
}

/// The place on row `y`.
fn item_at(items: &[Item], y: i32) -> Option<usize> {
    row_at(items, y).map(|(at, _)| at)
}

/// The place on row `y`, and which of its rows that is.
fn row_at(items: &[Item], y: i32) -> Option<(usize, i32)> {
    let mut row = 0;
    for (at, item) in items.iter().enumerate() {
        let rows = height(item);
        if y >= row && y < row + rows {
            return matches!(item, Item::Place { .. }).then_some((at, y - row));
        }
        row += rows;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_of_a_bookmark_are_between_it_and_the_next() {
        let place = |role| Item::Place {
            name: String::new(),
            path: PathBuf::new(),
            sign: Sign::Folder,
            letter: "",
            tint: QUIET,
            full: None,
            role,
        };
        let mark = |address: &str| place(Role::Mark(address.to_owned()));
        let items = [
            place(Role::Folder),
            Item::Gap,
            Item::Head("BOOKMARKS"),
            mark("a"),
            mark("b"),
            Item::Gap,
        ];
        let slot = |y, part, moving| slot_at(&items, y, part, moving);
        let before =
            |under, before: Option<&str>| Some(Slot { under, before: before.map(str::to_owned) });
        // the heading, and the blank row under the last
        assert_eq!(slot(2, None, None), before(2, Some("a")));
        assert_eq!(slot(5, None, None), before(4, None));
        // a folder: the edges of a row are beside it, its middle is into it
        assert_eq!(slot(4, Some(0.1), None), before(3, Some("b")));
        assert_eq!(slot(4, Some(0.5), None), None);
        assert_eq!(slot(4, Some(0.9), None), before(4, None));
        assert_eq!(slot(4, None, None), None);
        // a bookmark: by the half, or by the way it is going
        assert_eq!(slot(4, Some(0.4), Some("a")), before(3, Some("b")));
        assert_eq!(slot(4, None, Some("a")), before(4, None));
        assert_eq!(slot(3, None, Some("b")), before(2, Some("a")));
        // the places above are not bookmarks
        assert_eq!(slot(0, None, None), None);
        assert_eq!(slot(1, None, Some("a")), None);
    }
}
