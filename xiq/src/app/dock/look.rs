//! The dock's looks, and where everything of a dock is on its surface (pure).
//!
//! A [`Plan`] counts *along* the dock's edge, from the surface's left or top
//! end, and *deep* into the screen from that edge, so that no look has to know
//! which edge it is at.

use super::{Edge, ICON, TRIGGER};
use crate::config::{self as N, Look};
use crate::ui::render::deco::{Open, PAST};
use crate::ui::render::fb::Rect;
use crate::ui::scene::{Item, Style};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DockLook {
    #[default]
    Droplet,
    Floating,
    Islands,
    Tabs,
    Shelf,
    Full,
}

impl Look for DockLook {
    const ALL: &'static [Self] = &[DockLook::Droplet, DockLook::Floating, DockLook::Islands, DockLook::Tabs, DockLook::Shelf, DockLook::Full];

    fn name(self) -> &'static str {
        ["Droplet", "Floating", "Islands", "Tabs", "Shelf", "Full"][self as usize]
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
            DockLook::Full => Measures { thick: 60, lift: 9, flare: 0, round: 0.0, mark: 3.0, ..droplet },
        }
    }

    /// From one icon to the next.
    pub fn cell(self) -> u32 {
        self.measures().cell
    }

    /// Whether each app has a piece of its own.
    fn in_pieces(self) -> bool {
        matches!(self, DockLook::Islands | DockLook::Tabs)
    }
}

/// A dock of so many icons and its surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub look: DockLook,
    pub edge: Edge,
    icons: u32,
    /// The dock along its edge, flares and all.
    long: u32,
    /// Its surface has this much more around it for the shadow.
    room: u32,
}

impl Plan {
    /// `whole`: how long the edge is, for a dock that takes all of it.
    pub fn new(look: DockLook, edge: Edge, icons: usize, whole: u32, room: u32) -> Self {
        let mut plan = Plan { look, edge, icons: icons.max(1) as u32, long: whole, room };
        if !plan.stretches() {
            plan.long = plan.row() + 2 * (look.measures().pad + look.measures().flare);
        }
        plan
    }

    /// It is as long as its edge, whatever is on it.
    pub fn stretches(&self) -> bool {
        self.look == DockLook::Full
    }

    /// From the first icon's start to the last one's end.
    fn row(&self) -> u32 {
        (self.icons - 1) * self.cell() + ICON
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

    /// How far it reaches into the screen.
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
        let (long, deep) = (self.long + 2 * self.beside(), self.deep() + self.room);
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
        self.at((self.first() + k as u32 * m.cell).saturating_sub(more), 0, ICON + 2 * more, m.lift + ICON + BESIDE)
    }

    /// How much of it is out, in whole px, when it is `ext` of the way (0 to 1).
    pub fn out(&self, ext: f32) -> u32 {
        (self.deep() as f32 * ext.clamp(0.0, 1.0)).round() as u32
    }

    /// What is uncovered of it then.
    pub fn seen(&self, ext: f32) -> Rect {
        self.at(0, 0, self.long, self.out(ext))
    }

    /// Where it takes the pointer: what's uncovered of it, down to the screen's
    /// edge, or hidden, a thin strip there to call it back.
    pub fn input(&self, ext: f32) -> [i32; 4] {
        let (from, long) = self.body();
        let r = if ext > 0.05 { self.seen(ext) } else { self.at(from, 0, long, TRIGGER) };
        [r.x as i32, r.y as i32, r.w as i32, r.h as i32]
    }

    /// Its background when so much of it is out. What is off the edge slides
    /// in from beyond it, the rest grows out of it.
    pub fn shapes(&self, ext: f32, color: N::Rgba) -> Vec<Item> {
        let m = self.look.measures();
        let (from, long) = self.body();
        let tile = |k: u32| self.first() + k * m.cell - m.pad;
        match self.look {
            DockLook::Droplet => vec![self.grown(from, long, self.out(ext) as f32, color)],
            DockLook::Shelf => vec![self.grown(from, long, (m.thick as f32 * ext).round(), color)],
            DockLook::Tabs => (0..self.icons).map(|k| self.grown(tile(k), ICON + 2 * m.pad, self.out(ext) as f32, color)).collect(),
            DockLook::Floating => vec![self.card(from + self.beside(), long, ext, color)],
            DockLook::Islands => (0..self.icons).map(|k| self.card(tile(k) + self.beside(), ICON + 2 * m.pad, ext, color)).collect(),
            DockLook::Full => vec![self.strip(self.out(ext) as f32, color)],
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
            DockLook::Full => Some(0),
            DockLook::Islands | DockLook::Tabs | DockLook::Shelf => None,
        }
    }
}

/// How far around an icon it is lit and takes the pointer.
const BESIDE: u32 = 5;

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
