//! Folders side by side: the one in use with those it lies in at its left, and at its right
//! the one under the cursor. Only the one in use has a cursor and a selection; a click in
//! another takes that one into use.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use desk::shade;
use qxtui::Rect;
use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::{Ui, View};
use qxtui::render::{Style, TextStyle};

use super::super::folder_art::holds;
use super::super::kind::Kind;
use super::super::paint::{self, calm_colors, ink, row_colors, target_colors};
use super::super::place_look;
use super::{Files, Mode, Shape, Under, pale};
use crate::app::Msg;
use crate::read::{Entry, Folder, Group, Look, Shown};

/// The cells a column has at least, where there are several.
const NARROW: i32 = 20;
/// A pane narrower than this shows the folder in use alone.
const TWO: i32 = 28;
const MOST: i32 = 6;

/// Where the folder in use stands among the columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    /// The cells of a column, the line at its right among them.
    pub wide: i32,
    /// How many of the folders it lies in show at its left.
    parents: usize,
    /// There is room for the folder under the cursor.
    child: bool,
}

/// The columns of a pane `width` wide for a folder that lies in `depth` others; `None` where
/// its rows are not those of a folder, which then have the whole pane.
pub fn place(width: i32, depth: Option<usize>) -> Place {
    let alone = Place { x: 0, wide: width, parents: 0, child: false };
    let Some(depth) = depth.filter(|_| width >= TWO) else { return alone };
    let slots = (width / NARROW).clamp(2, MOST);
    let wide = width / slots;
    let parents = depth.min(slots as usize - 2);
    Place { x: parents as i32 * wide, wide, parents, child: true }
}

pub fn flow(place: Place, step: i32) -> Shape {
    let pitch = qxtui::Size::new(place.wide.max(2), step);
    let gap = qxtui::Size::new(1, 0);
    Shape { head: 0, left: place.x, pitch, gap, across: 1, heading: step, sideways: None }
}

/// A column that is not the folder in use.
#[derive(Clone)]
pub struct Pillar {
    pub path: Arc<Path>,
    pub shown: Option<Shown>,
    /// Which column it is, from the left.
    at: i32,
    /// The row that leads on to the folder in use.
    pub(in crate::app) on: Option<usize>,
    /// The first row shown, once the wheel has said.
    offset: Option<i32>,
    /// The name of that row.
    leads: Option<Box<OsStr>>,
}

impl Pillar {
    fn new(path: &Path, at: i32, leads: Option<&OsStr>) -> Pillar {
        let leads = leads.map(Box::from);
        Pillar { path: path.into(), shown: None, at, on: None, offset: None, leads }
    }

    fn find(&mut self) {
        let Some(shown) = &self.shown else { return };
        let leads = self.leads.as_deref();
        self.on = leads.and_then(|name| shown.iter().position(|entry| entry.name == name));
    }

    pub fn update(&mut self, shown: Shown) {
        self.shown = Some(shown);
        self.find();
    }

    fn rows(&self) -> i32 {
        self.shown.as_ref().map_or(0, |shown| i32::try_from(shown.len()).unwrap_or(i32::MAX))
    }

    /// The first row shown in a column of this height.
    fn first(&self, height: i32) -> i32 {
        let most = (self.rows() - height).max(0);
        let middle = || self.on.map_or(0, |on| on as i32 - height / 2);
        self.offset.unwrap_or_else(middle).clamp(0, most)
    }

    /// Where it lies in a pane this size.
    pub fn area(&self, place: Place, width: i32, height: i32) -> Rect {
        let x = self.at * place.wide;
        // the folder under the cursor has all that is left
        let wide = if self.at > place.parents as i32 { width - x } else { place.wide };
        Rect::new(x, 0, wide, height)
    }

    /// The row on line `y`, and whether it is a folder.
    pub fn row_at(&self, y: i32, step: i32, height: i32) -> Option<(usize, PathBuf, bool)> {
        let at = usize::try_from(self.first(height / step) + y / step).ok()?;
        let shown = self.shown.as_ref()?;
        let entry = shown.get(at)?;
        Some((at, shown.path_of(&entry), entry.is_folder()))
    }

    pub fn wheel(&mut self, by: i32, step: i32, height: i32) {
        let room = height / step;
        let first = self.first(room) + by;
        self.offset = Some(first.clamp(0, (self.rows() - room).max(0)));
    }

    pub fn is_read(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| {
            shown.settled || !matches!(shown.state, crate::read::State::Reading)
        })
    }
}

/// The columns beside the folder in use, as they are now or as they were left.
#[derive(Clone, Copy)]
pub enum Walk<'a> {
    Live(&'a [Held]),
    Kept(&'a [Pillar]),
}

impl<'a> Walk<'a> {
    pub fn iter(self) -> impl Iterator<Item = &'a Pillar> {
        let (live, kept): (&[Held], &[Pillar]) = match self {
            Walk::Live(held) => (held, &[]),
            Walk::Kept(pillars) => (&[], pillars),
        };
        live.iter().map(|held| &held.pillar).chain(kept)
    }
}

/// A column and the reading that fills it.
pub struct Held {
    folder: Folder,
    look: Look,
    pub pillar: Pillar,
}

impl Held {
    /// Takes in `shown` if it is its own.
    pub fn take(&mut self, shown: &mut Option<Shown>) {
        if let Some(shown) = shown.take_if(|shown| self.folder.sent(shown)) {
            self.pillar.update(shown);
        }
    }
}

impl Files {
    /// Opens the columns the current tab's half is to have, and lets go of the others.
    pub(in crate::app) fn walk(&mut self, ui: &mut Ui<Self>, mode: Mode) {
        let here = self.here().filter(|(_, folder)| *folder);
        let tab = self.tab();
        let place = match mode {
            Mode::Columns(place) => place,
            _ => place(0, None),
        };
        let path = tab.folder.path();
        let mut wanted: Vec<(PathBuf, i32, Option<Box<OsStr>>)> = Vec::new();
        for (up, above) in path.ancestors().skip(1).take(place.parents).enumerate() {
            let below = path.strip_prefix(above).ok().and_then(|below| below.iter().next());
            let at = (place.parents - 1 - up) as i32;
            wanted.push((above.to_owned(), at, below.map(Box::from)));
        }
        if let Some((below, _)) = here.filter(|_| place.child) {
            wanted.push((below, place.parents as i32 + 1, None));
        }
        // each with the order its folder is looked at in
        let wanted: Vec<_> = wanted
            .into_iter()
            .map(|(path, at, leads)| {
                let (_, look) = self.look_at(&path, Look::default());
                (path, at, leads, Look { group: Group::None, ..look })
            })
            .collect();
        let like = |held: &Held, path: &Path, look: &Look| {
            let order = |l: &Look| (l.hidden, l.folders_first, l.sort, l.descending);
            &*held.pillar.path == path && order(&held.look) == order(look)
        };
        let fits = tab.walk.len() == wanted.len()
            && tab.walk.iter().zip(&wanted).all(|(held, (path, at, leads, look))| {
                like(held, path, look) && (held.pillar.at, &held.pillar.leads) == (*at, leads)
            });
        if fits {
            return;
        }
        let mut old = std::mem::take(&mut self.tab_mut().walk);
        let walk = wanted
            .into_iter()
            .map(|(path, at, leads, look)| {
                if let Some(found) = old.iter().position(|held| like(held, &path, &look)) {
                    let mut held = old.swap_remove(found);
                    let pillar = &mut held.pillar;
                    if pillar.leads != leads || pillar.at != at {
                        pillar.offset = None;
                    }
                    (pillar.at, pillar.leads) = (at, leads);
                    pillar.find();
                    return held;
                }
                let sender = ui.sender();
                let send = move |shown| sender.post(Msg::Walked(shown));
                let folder = Folder::open(path.clone(), look.clone(), send);
                Held { folder, pillar: Pillar::new(&path, at, leads.as_deref()), look }
            })
            .collect();
        self.tab_mut().walk = walk;
    }
}

/// How a name in a column is shown.
#[derive(Clone, Copy)]
pub struct Shows {
    /// It has the band of what is selected, or of where the way leads on.
    pub lit: bool,
    /// It is the one keys act on.
    pub cursor: bool,
    pub hover: bool,
    /// What is dragged would go into it.
    pub into: bool,
    pub calm: bool,
    /// A folder has a sign that it leads to a further column.
    pub leads: bool,
}

/// The cells of an entry's `area` that its sign and its name, `wide` columns, have.
pub fn held(area: Rect, wide: i32) -> std::ops::Range<i32> {
    area.x + 1..(area.x + 4 + wide).min(area.right() - 1)
}

/// One name in a column, with its sign before it.
pub fn row(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    area: Rect,
    shown: &Shown,
    (entry, name): (&Entry<'_>, &str),
    shows: Shows,
) {
    let theme = canvas.theme();
    let Shows { lit, cursor, hover, into, calm, leads } = shows;
    let (fg, bg) = match () {
        () if into => target_colors(theme),
        () if calm && lit => calm_colors(canvas),
        () => row_colors(canvas, lit),
    };
    let marked = lit || hover || into;
    let ground = if marked { bg } else { theme.panel_bg };
    if marked {
        let state = PartState { focus: !calm, hover: !lit, current: lit, ..PartState::default() };
        canvas.part(Part::Row(bg), area, state);
        canvas.fill_rect(area, bg);
    }
    let cut = pale(cx.app, entry);
    let strong = ink(if cut { theme.dim } else { fg }, ground);
    let kind = Kind::of(entry.kind, entry.name);
    let known =
        (kind == Kind::Folder).then(|| cx.app.known.get(&shown.path_of(entry)).copied()).flatten();
    let tint = match kind {
        _ if cut => theme.dim,
        Kind::Folder => holds(known).accent_of(shade::all(theme)),
        kind => kind.colour(theme),
    };
    let (sign, letter) = match known.and_then(place_look) {
        Some((sign, letter, _)) => (sign, letter),
        None => (kind.sign(), kind.letter()),
    };
    let (x, y) = (area.x, area.y);
    let mark = Part::Mark { sign, ink: tint, ground };
    canvas.part(mark, Rect::new(x + 1, y, 2, 1), PartState::default());
    canvas.text(x + 1, y, letter, ink(tint, ground));
    if lit && !calm && !canvas.has_shapes() {
        canvas.text(x, y, "▌", ink(theme.accent, ground));
    }
    let end = x + area.w - 1;
    let quiet = TextStyle { fg: theme.dim, ..strong };
    let after = match () {
        () if entry.is_folder() && leads => {
            Some(((Sign::ChevronRight, "›"), if lit { strong } else { quiet }))
        }
        () if entry.link => Some(((Sign::ArrowUpRight, "↗"), quiet)),
        () => None,
    };
    let after = after.filter(|_| area.w > 8);
    if let Some((sign, style)) = after {
        paint::sign(canvas, Rect::new(end - 1, y, 1, 1), sign, style);
    }
    let room = end - x - 4 - if leads || after.is_some() { 2 } else { 0 };
    let wrote = canvas.text_fit(x + 4, y, room, name, strong);
    if into {
        canvas.style(x + 4, y, wrote, Style::BOLD);
    } else if cursor && !calm {
        let mark = if lit { Style::BOLD } else { Style::BOLD | Style::UNDERLINE };
        canvas.style(x + 4, y, wrote, mark);
    }
}

/// The line at the right of a column.
fn edge(canvas: &mut Canvas<'_>, x: i32) {
    let theme = canvas.theme();
    let line = ink(theme.border, theme.panel_bg);
    for y in 0..canvas.height() {
        canvas.text(x, y, "│", line);
    }
}

/// What shows in the columns. `beside`: the column and row under the pointer that are not of the
/// folder in use, and whether what is dragged would go into it.
pub fn paint(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    place: Place,
    flow: &super::Flow,
    shown: std::ops::Range<usize>,
    under: Under,
    beside: Option<((usize, usize), bool)>,
) {
    let seen = cx.app.seen();
    let (listing, calm, step) = (seen.listing, seen.calm, seen.spacing.step);
    for at in shown {
        let Some(list) = &listing.shown else { break };
        let area = flow.rect(at, listing.offset);
        let area = Rect { w: area.w, h: step, ..area };
        let cursor = listing.cursor_row() == Some(at);
        // the cursor drives the next column: it has the band while nothing else is picked
        let lit = listing.is_selected(at) || (cursor && !calm && listing.picked().is_empty());
        let Some(entry) = list.get(at) else { break };
        let shows = Shows {
            lit,
            cursor,
            hover: under.hover == Some(at),
            into: under.into == Some(at),
            calm,
            leads: true,
        };
        row(cx, canvas, area, list, (&entry, &cx.app.name_of(&entry)), shows);
    }
    for (index, pillar) in seen.walk.iter().enumerate() {
        let area = pillar.area(place, canvas.width(), canvas.height());
        if let Some(list) = &pillar.shown {
            let first = pillar.first(area.h / step);
            let rows = (first..pillar.rows()).zip((0..).step_by(step as usize));
            for (at, y) in rows.take_while(|&(_, y)| y < area.h) {
                let at = at as usize;
                let line = Rect::new(area.x, y, area.w - 1, step);
                let lit = pillar.on == Some(at);
                let into = beside.filter(|&(place, _)| place == (index, at)).map(|(_, into)| into);
                // where the way leads on is no selection: it has the calm ground
                let shows = Shows {
                    lit,
                    hover: into == Some(false),
                    into: into == Some(true),
                    calm: true,
                    leads: true,
                    cursor: false,
                };
                let Some(entry) = list.get(at) else { break };
                row(cx, canvas, line, list, (&entry, &cx.app.name_of(&entry)), shows);
            }
        }
        if area.right() < canvas.width() {
            edge(canvas, area.right() - 1);
        }
    }
    if place.child {
        edge(canvas, place.x + place.wide - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fit_the_width_and_the_depth() {
        let at = |width, depth| {
            let place = place(width, depth);
            (place.x, place.wide, place.parents, place.child)
        };
        assert_eq!(at(100, Some(9)), (60, 20, 3, true));
        // near the top there are fewer above, and the folder under the cursor has more room
        assert_eq!(at(100, Some(1)), (20, 20, 1, true));
        assert_eq!(at(45, Some(9)), (0, 22, 0, true));
        assert_eq!(at(400, Some(9)), (264, 66, 4, true));
        assert_eq!(at(27, Some(9)), (0, 27, 0, false));
        // search results and shelves lie in no folder
        assert_eq!(at(100, None), (0, 100, 0, false));
        assert_eq!(at(0, Some(3)), (0, 0, 0, false));
    }
}
