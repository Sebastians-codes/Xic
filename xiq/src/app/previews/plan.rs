//! Where the previews of an app's windows go on their panel, and what the
//! panel looks like around the pictures, which are the compositor's to draw.

use crate::config as N;
use crate::model::Target;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

/// A picture's place as long as there is room, and at least.
const LARGEST: u32 = 224;
const LEAST: u32 = 112;
/// Between the panel's side and what is on it, and between that.
const PAD: u32 = 6;
const GAP: u32 = 4;
/// Around a picture and its title.
const IN: u32 = 6;
const TITLE: u32 = 26;
/// What says that there are more.
const MORE: u32 = 48;
const CLOSE: u32 = 20;
const DOT: u32 = 6;
pub const RADIUS: f32 = 18.0;
/// The corners xic gives its pictures.
const PICTURE_RADIUS: f32 = 10.0;

/// How high a picture's place `w` wide is: as wide screens are.
fn high(w: u32) -> u32 {
    w * 5 / 8
}

/// How deep the panel is at most, from its side at the dock.
pub fn deepest(column: bool) -> u32 {
    let picture = if column { LARGEST } else { high(LARGEST) + TITLE };
    picture + 2 * (IN + PAD)
}

/// One window's place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub whole: Rect,
    pub picture: Rect,
    title: Rect,
    close: Rect,
}

impl Cell {
    fn new(x: u32, y: u32, w: u32) -> Self {
        let (x0, y0) = (x + IN, y + IN);
        Cell {
            whole: Rect::new(x, y, w + 2 * IN, high(w) + TITLE + 2 * IN),
            title: Rect::new(x0 + 2, y0, w - CLOSE - 6, TITLE - 4),
            close: Rect::new(x0 + w - CLOSE, y0 + (TITLE - 4 - CLOSE) / 2, CLOSE, CLOSE),
            picture: Rect::new(x0, y0 + TITLE, w, high(w)),
        }
    }
}

/// A window as its preview has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub id: String,
    pub name: String,
    pub focused: bool,
    pub minimized: bool,
}

/// The panel, from its own corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub size: (u32, u32),
    pub cells: Vec<Cell>,
    /// Where it says how many more there are.
    more: Option<(Rect, usize)>,
}

impl Plan {
    /// Of `n` windows beside each other, or one over another in a `column`, on
    /// a side that is `room` long: smaller the more there are, and once they
    /// are as small as they get, only as many as go on it.
    pub fn new(n: usize, column: bool, room: u32) -> Self {
        let long = |w: u32| 2 * IN + if column { high(w) + TITLE } else { w };
        let row = |n: u32, w: u32| 2 * PAD + n * long(w) + n.saturating_sub(1) * GAP;
        let n32 = n.max(1) as u32;
        let widths = (LEAST..=LARGEST).rev();
        let (shown, w) = match widths.into_iter().find(|w| row(n32, *w) <= room) {
            Some(w) => (n, w),
            None => {
                let left = room.saturating_sub(2 * PAD + MORE);
                ((left / (long(LEAST) + GAP)).max(1) as usize, LEAST)
            }
        };
        let at = |k: u32| PAD + k * (long(w) + GAP);
        let cell = |k: u32| if column { Cell::new(PAD, at(k), w) } else { Cell::new(at(k), PAD, w) };
        let cells: Vec<Cell> = (0..shown as u32).map(cell).collect();
        let (across, end) = (2 * IN + if column { w } else { high(w) + TITLE }, at(shown as u32));
        let more = (n > shown).then(|| {
            let rect = if column { Rect::new(PAD, end, across, MORE) } else { Rect::new(end, PAD, MORE, across) };
            (rect, n - shown)
        });
        let end = if more.is_some() { end + MORE + PAD } else { row(shown as u32, w) };
        let across = across + 2 * PAD;
        Plan { size: if column { (across, end) } else { (end, across) }, cells, more }
    }

    /// What is under a pointer there.
    pub fn at(&self, x: f64, y: f64) -> Option<Target> {
        let on = |r: Rect| x >= r.x as f64 && y >= r.y as f64 && x < r.right() as f64 && y < r.bottom() as f64;
        let k = self.cells.iter().position(|c| on(c.whole))?;
        Some(if on(self.cells[k].close) { Target::PreviewClose(k as u8) } else { Target::Preview(k as u8) })
    }

    /// What it looks like with its corner at `(dx, dy)`, its background first,
    /// and where it takes the pointer.
    pub fn draw(&self, windows: &[Window], hover: Option<Target>, (dx, dy): (u32, u32), fonts: &FontSet) -> (Vec<Item>, Vec<(Rect, Target)>) {
        let ((w, h), color) = (self.size, N::menu_bg());
        let mut items = vec![Item::Card { x: 0.0, y: 0.0, w: w as f32, h: h as f32, fillet: 0.0, top_radius: RADIUS, radius: RADIUS, color }];
        let mut hits = Vec::new();
        for (k, (cell, window)) in self.cells.iter().zip(windows).enumerate() {
            let (whole, close) = (Target::Preview(k as u8), Target::PreviewClose(k as u8));
            window.draw(cell, hover.filter(|t| [whole, close].contains(t)).map(|t| t == close), fonts, &mut items);
            hits.extend([(cell.close, close), (cell.whole, whole)]);
        }
        if let Some((at, n)) = self.more {
            let line = |y, h, text: String, size, color| label(Rect::new(at.x, y, at.w, h), text, color, size, HAlign::Center);
            let middle = at.y + at.h / 2;
            items.push(line(middle - 20, 22, format!("+{n}"), 16.0, N::fg()));
            items.push(line(middle, 16, "more".into(), 11.0, N::dim()));
        }
        crate::ui::scene::translate_items(&mut items, dx, dy);
        let there = |r: Rect| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
        (items, hits.into_iter().map(|(r, t)| (there(r), t)).collect())
    }
}

fn label(rect: Rect, text: String, color: N::Rgba, size: f32, halign: HAlign) -> Item {
    Item::Text { rect, text, color, size, family: Family::Sans, tracking: 0.0, halign, valign: Align::Center, clip: false, tag: None }
}

fn fill(rect: Rect, color: N::Rgba, radius: f32) -> Item {
    Item::Panel { rect, style: Style::default().bg(color).radius(radius), tag: None }
}

impl Window {
    /// Its cell: under the pointer it is lit and has its close button, which is
    /// lit itself if `hover` says that the pointer is on that.
    fn draw(&self, cell: &Cell, hover: Option<bool>, fonts: &FontSet, out: &mut Vec<Item>) {
        if hover.is_some() {
            out.push(fill(cell.whole, N::hover_tint(), 12.0));
        }
        // (What shows of a picture's place beside one of another shape.)
        out.push(fill(cell.picture, N::sel_tint(), PICTURE_RADIUS));
        let mut at = cell.title;
        if self.focused {
            let dot = Rect::new(at.x, at.y + (at.h - DOT) / 2, DOT, DOT);
            out.push(fill(dot, N::accent(), DOT as f32 / 2.0));
            at = Rect::new(at.x + DOT + 6, at.y, at.w - DOT - 6, at.h);
        }
        let color = if self.minimized { N::dim() } else { N::fg() };
        out.push(label(at, fonts.elide(Family::Sans, &self.name, 12.5, at.w), color, 12.5, HAlign::Left));
        if let Some(on) = hover {
            if on {
                out.push(fill(cell.close, N::press_tint(), 6.0));
            }
            let (c, s) = (cell.close, 10);
            let color = if on { N::error_ink() } else { N::fg() };
            out.push(Item::Icon { rect: Rect::new(c.x + (c.w - s) / 2, c.y + (c.h - s) / 2, s, s), icon: Icon::Cross, color });
        }
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
