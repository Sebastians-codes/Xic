//! The dock's looks, and where everything of a dock is on its surface (pure).
//!
//! A [`Plan`] counts *along* the dock's edge, from the surface's left or top
//! end, and *deep* into the screen from that edge, so that no look has to know
//! which edge it is at.

use super::{Edge, ICON, SMALL, TRIGGER};
use crate::bar::full::CURVE;
use crate::config::{self as N, Look};
use crate::ui::render::deco::{Open, PAST};
use crate::ui::render::fb::Rect;
use crate::ui::scene::{Item, ScreenEdge, Style};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockLook {
    Droplet,
    Floating,
    Islands,
    Tabs,
    Shelf,
    Full,
    /// As the bar is that one has at first.
    #[default]
    Curved,
}

impl Look for DockLook {
    const ALL: &'static [Self] = &[DockLook::Droplet, DockLook::Floating, DockLook::Islands, DockLook::Tabs, DockLook::Shelf, DockLook::Full, DockLook::Curved];

    fn name(self) -> &'static str {
        ["Droplet", "Floating", "Islands", "Tabs", "Shelf", "Full", "Curved"][self as usize]
    }
}

/// A look's measures (layout px).
struct Measures {
    /// Between the screen's edge and the body.
    off: u32,
    /// How deep the body is.
    thick: u32,
    /// From the screen's edge to the icons.
    lift: u32,
    /// From one icon to the next.
    cell: u32,
    /// What the body has beside its first and its last icon.
    pad: u32,
    /// How far it flares into the edge, beside the body.
    flare: u32,
    round: f32,
    /// How deep the middle of the marks of open windows is.
    mark: f32,
}

impl DockLook {
    /// What is said of it in the settings.
    pub fn about(self) -> &'static str {
        match self {
            DockLook::Droplet => "one piece that grows out of the edge",
            DockLook::Floating => "one piece, a little off the edge",
            DockLook::Islands => "each app on a tile of its own, off the edge",
            DockLook::Tabs => "each app grows out of the edge by itself",
            DockLook::Shelf => "a low board that the icons stand on",
            DockLook::Full => "as long as the screen's edge",
            DockLook::Curved => "as long as the edge, its ends curving into the screen's sides",
        }
    }

    fn measures(self) -> Measures {
        let droplet = Measures { off: 0, thick: super::THICK, lift: 12, cell: 56, pad: 12, flare: 12, round: 18.0, mark: 4.0 };
        match self {
            DockLook::Droplet => droplet,
            DockLook::Floating => Measures { off: 8, lift: 20, flare: 0, mark: 14.0, ..droplet },
            DockLook::Islands => Measures { off: 8, thick: 64, lift: 20, cell: ICON + 22, pad: 7, flare: 0, round: 16.0, mark: 14.0 },
            // (The flares of two beside each other meet at the edge.)
            DockLook::Tabs => Measures { thick: 64, cell: ICON + 28, pad: 6, flare: 8, round: 16.0, mark: 5.0, ..droplet },
            DockLook::Shelf => Measures { thick: 24, pad: 16, flare: 10, round: 10.0, mark: 6.0, ..droplet },
            DockLook::Full | DockLook::Curved => Measures { thick: 60, lift: 9, flare: 0, round: 0.0, mark: 3.0, ..droplet },
        }
    }

    /// From one icon to the next.
    pub fn cell(self) -> u32 {
        self.measures().cell
    }

    /// It is as long as its edge, whatever is on it.
    pub fn stretches(self) -> bool {
        matches!(self, DockLook::Full | DockLook::Curved)
    }

    /// How far its ends run on along the screen's sides: as far as those of the
    /// bar that is curved.
    fn curve(self) -> u32 {
        if self == DockLook::Curved { CURVE } else { 0 }
    }

    /// Whether each app has a piece of its own.
    fn in_pieces(self) -> bool {
        matches!(self, DockLook::Islands | DockLook::Tabs)
    }
}

/// How many icons a dock has: of pinned apps, and after them of what else is
/// open, which is a part of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Icons {
    pub pinned: usize,
    pub open: usize,
}

impl Icons {
    pub fn all(self) -> usize {
        self.pinned + self.open
    }

    /// Which of the pinned an icon would be that is let go of `along` px after
    /// where the first one begins, `k` being its place now; `None` if it stays
    /// what is only open.
    pub fn slot(self, look: DockLook, k: usize, along: f64) -> Option<usize> {
        let slot = (along / look.cell() as f64).round().max(0.0) as usize;
        if k < self.pinned {
            return Some(slot.min(self.pinned - 1));
        }
        // Half way between the two parts, or before all there is.
        let line = match self.pinned as f64 * look.cell() as f64 {
            0.0 => -(ICON as f64) / 2.0,
            next => next + (PART as f64 - (look.cell() - ICON) as f64) / 2.0 - ICON as f64 / 2.0,
        };
        (along < line).then_some(slot.min(self.pinned))
    }
}

impl From<usize> for Icons {
    fn from(pinned: usize) -> Self {
        Icons { pinned, open: 0 }
    }
}

/// A dock of so many icons and its surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub look: DockLook,
    pub edge: Edge,
    icons: u32,
    /// The icon that begins a part of its own, a little off the one before.
    parted: Option<u32>,
    /// The dock along its edge, flares and all.
    long: u32,
    /// Its surface has this much more around it for the shadow.
    room: u32,
}

impl Plan {
    /// `whole`: how long the edge is, for a dock that takes all of it.
    pub fn new(look: DockLook, edge: Edge, icons: impl Into<Icons>, whole: u32, room: u32) -> Self {
        let icons = icons.into();
        let parted = (icons.pinned > 0 && icons.open > 0).then_some(icons.pinned as u32);
        let mut plan = Plan { look, edge, icons: icons.all().max(1) as u32, parted, long: whole, room };
        if !plan.stretches() {
            plan.long = plan.row() + 2 * (look.measures().pad + look.measures().flare);
        }
        plan
    }

    /// It is as long as its edge, whatever is on it.
    pub fn stretches(&self) -> bool {
        self.look.stretches()
    }

    /// From the first icon's start to the last one's end.
    fn row(&self) -> u32 {
        self.start(self.icons - 1) + ICON
    }

    /// How far icon `k` begins after the first one does.
    pub fn start(&self, k: u32) -> u32 {
        k * self.cell() + if self.parted.is_some_and(|p| k >= p) { PART } else { 0 }
    }

    /// The line between its two parts, if it has two and is in one piece.
    pub fn line(&self) -> Option<Item> {
        let style = Style::default().bg(crate::widgets::with_alpha(N::fg(), 0.22)).radius(1.0);
        Some(Item::Panel { rect: self.divider()?, style, tag: None })
    }

    /// Where a minimized window's own icon goes, on the `tile` at its place.
    pub fn small(tile: Rect) -> Rect {
        let off = (ICON - SMALL) / 2;
        Rect::new(tile.x + off, tile.y + off, SMALL, SMALL)
    }

    /// What is under it.
    pub fn tile(rect: Rect) -> Item {
        Item::Panel { rect, style: Style::default().bg(N::sel_tint()).radius(10.0), tag: None }
    }

    fn divider(&self) -> Option<Rect> {
        let k = self.parted.filter(|_| !self.look.in_pieces())?;
        let m = self.look.measures();
        // Half way between the icons beside it.
        let along = self.first() + (self.start(k - 1) + ICON + self.start(k)) / 2;
        Some(self.at(along.saturating_sub(1), m.lift + (ICON - LINE) / 2, 2, LINE))
    }

    pub fn cell(&self) -> u32 {
        self.look.cell()
    }

    /// Where along it the first icon is.
    fn first(&self) -> u32 {
        self.long.saturating_sub(self.row()) / 2
    }

    /// The dock without its flares: from where along it, and how long.
    fn body(&self) -> (u32, u32) {
        let flare = self.look.measures().flare;
        (flare, self.long - 2 * flare)
    }

    /// How far it reaches into the screen, but for the ends of a curved one.
    pub fn deep(&self) -> u32 {
        let m = self.look.measures();
        // (What stands on a shelf is higher than it, and lit a little beyond.)
        (m.off + m.thick).max(m.lift + ICON + BESIDE)
    }

    /// The room for the shadow at both its ends: none beyond the screen.
    fn beside(&self) -> u32 {
        if self.stretches() { 0 } else { self.room }
    }

    /// Its surface, with the room for its shadow.
    pub fn surface(&self) -> (u32, u32) {
        let (long, deep) = (self.long + 2 * self.beside(), self.deep() + self.look.curve() + self.room);
        if self.edge.vertical() { (deep, long) } else { (long, deep) }
    }

    /// A part of it on its surface.
    fn at(&self, along: u32, deep: u32, long: u32, thick: u32) -> Rect {
        let ((w, h), along) = (self.surface(), along + self.beside());
        match self.edge {
            Edge::Bottom => Rect::new(along, h - deep - thick, long, thick),
            Edge::Top => Rect::new(along, deep, long, thick),
            Edge::Left => Rect::new(deep, along, thick, long),
            Edge::Right => Rect::new(w - deep - thick, along, thick, long),
        }
    }

    /// The icon that begins `from` px after where the first one does.
    pub fn icon(&self, from: u32) -> Rect {
        self.at(self.first() + from, self.look.measures().lift, ICON, ICON)
    }

    /// Where the pointer is on icon `k`: from the screen's edge on, which is
    /// the easiest to hit.
    pub fn takes(&self, k: usize) -> Rect {
        let m = self.look.measures();
        let more = if self.look.in_pieces() { m.pad } else { BESIDE };
        self.at((self.first() + self.start(k as u32)).saturating_sub(more), 0, ICON + 2 * more, m.lift + ICON + BESIDE)
    }

    /// How much of it is out, in whole px, when it is `ext` of the way (0 to 1).
    pub fn out(&self, ext: f32) -> u32 {
        (self.deep() as f32 * ext.clamp(0.0, 1.0)).round() as u32
    }

    /// What is uncovered of it then.
    pub fn seen(&self, ext: f32) -> Rect {
        self.at(0, 0, self.long, self.out(ext) + self.curved(ext))
    }

    /// How far its ends run on then: they come and go with it.
    fn curved(&self, ext: f32) -> u32 {
        (self.look.curve() as f32 * ext.clamp(0.0, 1.0)).round() as u32
    }

    /// Where it takes the pointer: what's uncovered of it, down to the screen's
    /// edge, or hidden, a thin strip there to call it back. (Between a curved
    /// one's ends is what lies behind it.)
    pub fn input(&self, ext: f32) -> [i32; 4] {
        let (from, long) = self.body();
        let r = if ext > 0.05 { self.at(0, 0, self.long, self.out(ext)) } else { self.at(from, 0, long, TRIGGER) };
        [r.x as i32, r.y as i32, r.w as i32, r.h as i32]
    }

    /// Its background when so much of it is out. What is off the edge slides
    /// in from beyond it, the rest grows out of it.
    pub fn shapes(&self, ext: f32, color: N::Rgba) -> Vec<Item> {
        let m = self.look.measures();
        let (from, long) = self.body();
        let tile = |k: u32| self.first() + self.start(k) - m.pad;
        match self.look {
            DockLook::Droplet => vec![self.grown(from, long, self.out(ext) as f32, color)],
            DockLook::Shelf => vec![self.grown(from, long, (m.thick as f32 * ext).round(), color)],
            DockLook::Tabs => (0..self.icons).map(|k| self.grown(tile(k), ICON + 2 * m.pad, self.out(ext) as f32, color)).collect(),
            DockLook::Floating => vec![self.card(from + self.beside(), long, ext, color)],
            DockLook::Islands => (0..self.icons).map(|k| self.card(tile(k) + self.beside(), ICON + 2 * m.pad, ext, color)).collect(),
            DockLook::Full => vec![self.strip(self.out(ext) as f32, color)],
            DockLook::Curved => vec![self.bent(ext, color)],
        }
    }

    /// A piece that comes `ext` px out of the edge.
    fn grown(&self, along: u32, long: u32, ext: f32, color: N::Rgba) -> Item {
        let ((w, h), m) = (self.surface(), self.look.measures());
        let (at, long) = ((along + self.beside()) as f32, long as f32);
        let (fillet, radius) = (m.flare as f32, m.round);
        match self.edge {
            Edge::Bottom => Item::Rise { x: at, bottom: h as f32 + PAST, w: long, ext: ext + PAST, fillet, radius, color },
            Edge::Top => Item::Droplet { x: at, y: 0.0, w: long, ext, fillet, radius, color },
            Edge::Left => Item::SideDrop { edge: 0.0, top: at, h: long, ext, fillet, radius, color, left: true },
            Edge::Right => Item::SideDrop { edge: w as f32 + PAST, top: at, h: long, ext: ext + PAST, fillet, radius, color, left: false },
        }
    }

    /// A piece off the edge that begins `at` there on its surface, slid in as
    /// far as the dock is out.
    fn card(&self, at: u32, long: u32, ext: f32, color: N::Rgba) -> Item {
        let ((w, h), m) = (self.surface(), self.look.measures());
        let (at, long, thick, out) = (at as f32, long as f32, m.thick as f32, self.out(ext) as f32);
        let (x, y) = match self.edge {
            Edge::Bottom => (at, h as f32 - out),
            Edge::Top => (at, out - thick),
            Edge::Left => (out - thick, at),
            Edge::Right => (w as f32 - out, at),
        };
        let (w, h) = if self.edge.vertical() { (thick, long) } else { (long, thick) };
        Item::Card { x, y, w, h, fillet: 0.0, top_radius: m.round, radius: m.round, color }
    }

    /// All along the edge, `ext` px of it out.
    fn strip(&self, ext: f32, color: N::Rgba) -> Item {
        let ((w, h), long) = (self.surface(), self.long as f32 + PAST);
        let (x, y, w, h) = match self.edge {
            Edge::Bottom => (0.0, h as f32 - ext, long, ext + PAST),
            Edge::Top => (0.0, 0.0, long, ext),
            Edge::Left => (0.0, 0.0, ext, long),
            Edge::Right => (w as f32 - ext, 0.0, ext + PAST, long),
        };
        Item::Card { x, y, w, h, fillet: 0.0, top_radius: 0.0, radius: 0.0, color }
    }

    /// The same with its ends curving on into the screen's sides.
    fn bent(&self, ext: f32, color: N::Rgba) -> Item {
        let at = match self.edge {
            Edge::Bottom => ScreenEdge::Bottom,
            Edge::Top => ScreenEdge::Top,
            Edge::Left => ScreenEdge::Left,
            Edge::Right => ScreenEdge::Right,
        };
        let rect = self.at(0, 0, self.long, self.out(ext));
        Item::Curved { rect, at, drop: self.curved(ext) as f32, past: PAST, color }
    }

    /// Which of its sides go on beyond the screen, and have no outline. (One
    /// that is off its edge does while it comes or goes.)
    pub fn open(&self, ext: f32) -> Open {
        let m = self.look.measures();
        let (cut, ends) = (m.off == 0 || self.out(ext) < m.thick, self.stretches());
        let at = |edge: Edge| if edge.vertical() == self.edge.vertical() { cut && edge == self.edge } else { ends };
        Open { top: at(Edge::Top), right: at(Edge::Right), bottom: at(Edge::Bottom), left: at(Edge::Left), top_row: 0 }
    }

    /// What is behind an icon `at` its place, the dock so far out: its tile in
    /// the accent if it is the `focused` app's, and lit under the pointer.
    pub fn behind(&self, at: Rect, focused: bool, hovered: bool, ext: f32) -> Vec<Item> {
        let own = (focused && self.look == DockLook::Islands).then(|| crate::widgets::with_alpha(N::accent(), 0.22));
        let lit = hovered.then(N::hover_tint);
        let fill = |color| {
            if self.look == DockLook::Islands {
                // (All of the tile, which is dragged along with its icon.)
                let pad = self.look.measures().pad;
                let along = if self.edge.vertical() { at.y } else { at.x };
                return self.card(along.saturating_sub(pad), ICON + 2 * pad, ext, color);
            }
            let rect = Rect::new(at.x.saturating_sub(BESIDE), at.y.saturating_sub(BESIDE), ICON + 2 * BESIDE, ICON + 2 * BESIDE);
            Item::Panel { rect, style: Style::default().bg(color).radius(12.0), tag: None }
        };
        own.into_iter().chain(lit).map(fill).collect()
    }

    /// The marks by an icon `at` its place for its `windows`, three at most: in
    /// the accent, softer where the app is not the `focused` one.
    pub fn marks(&self, at: Rect, windows: usize, focused: bool) -> Vec<Item> {
        let n = windows.min(3);
        let color = if focused { N::accent() } else { crate::widgets::with_alpha(N::accent(), 0.55) };
        // Dots, or along a whole edge a line: longer for the focused app, in as
        // many parts as there are windows.
        let (long, thick, apart) = if self.stretches() {
            let all = if focused { 30.0 } else { 18.0 };
            ((all - 3.0 * n.saturating_sub(1) as f32) / n.max(1) as f32, 3.0, 3.0)
        } else {
            (4.0, 4.0, 3.0)
        };
        let ((w, h), deep) = (self.surface(), self.look.measures().mark);
        let middle = if self.edge.vertical() { at.y } else { at.x } as f32 + ICON as f32 / 2.0;
        let mark = |k: usize| {
            let along = middle + (k as f32 - (n - 1) as f32 / 2.0) * (long + apart);
            let (cx, cy) = match self.edge {
                Edge::Bottom => (along, h as f32 - deep),
                Edge::Top => (along, deep),
                Edge::Left => (deep, along),
                Edge::Right => (w as f32 - deep, along),
            };
            let (w, h) = if self.edge.vertical() { (thick, long) } else { (long, thick) };
            Item::Pill { x: cx - w / 2.0, y: cy - h / 2.0, w, h, color }
        };
        (0..n).map(mark).collect()
    }

    /// Where it is on a screen of that size, from the edge on and without its
    /// flares; `above`: what a stretched one leaves free of a side over it.
    pub fn on_screen(&self, (sw, sh): (u32, u32), above: u32) -> Rect {
        let ((_, long), deep) = (self.body(), self.deep());
        let along = |all: u32| if self.stretches() { above } else { all.saturating_sub(long) / 2 };
        match self.edge {
            Edge::Bottom => Rect::new(along(sw), sh.saturating_sub(deep), long, deep),
            Edge::Top => Rect::new(along(sw), 0, long, deep),
            Edge::Left => Rect::new(0, along(sh), deep, long),
            Edge::Right => Rect::new(sw.saturating_sub(deep), along(sh), deep, long),
        }
    }

    /// Where its surface begins there.
    pub fn origin(&self, (sw, sh): (u32, u32), above: u32) -> (i32, i32) {
        let (w, h) = self.surface();
        let (right, bottom) = (sw as i32 - w as i32, sh as i32 - h as i32);
        let along = |rest: i32| if self.stretches() { above as i32 } else { rest / 2 };
        match self.edge {
            Edge::Bottom => (along(right), bottom),
            Edge::Top => (along(right), 0),
            Edge::Left => (0, along(bottom)),
            Edge::Right => (right, along(bottom)),
        }
    }

    /// How much of its ends is not part of the flat side that it turns to the
    /// screen, where cards can climb onto it; `None`: it has no such side.
    pub fn flat(&self) -> Option<u32> {
        match self.look {
            DockLook::Droplet | DockLook::Floating => Some(self.look.measures().round as u32),
            DockLook::Full | DockLook::Curved => Some(self.look.curve()),
            DockLook::Islands | DockLook::Tabs | DockLook::Shelf => None,
        }
    }
}

/// How far around an icon it is lit and takes the pointer.
const BESIDE: u32 = 5;
/// How much further apart its two parts are than its icons, and how long the
/// line between them.
const PART: u32 = 14;
const LINE: u32 = 28;

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
