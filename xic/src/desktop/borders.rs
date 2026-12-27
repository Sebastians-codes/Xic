//! The borders of the windows: what is just beside one takes hold of it there,
//! and dragging that resizes it. Between two tiles the nearer has it. What a
//! client draws is never taken from it.

use layout::{Point, Rect, WindowId};

use super::Desktop;
use super::grab::{LEFT, shape_of};

/// How far beside a window its border is.
const REACH: i32 = 8;
/// How far along it from a corner both sides are held.
const CORNER: i32 = 20;

/// `xdg_toplevel.resize_edge`'s bits.
const TOP: u32 = 1;
const BOTTOM: u32 = 2;
const LEFT_SIDE: u32 = 4;
const RIGHT_SIDE: u32 = 8;

/// How far a point is beside a window at `rect`, and the edges it is by.
/// `None` where it is further than a border reaches, or not beside it.
fn beside(rect: Rect, at: Point) -> Option<(i32, u32)> {
    let off = |at: i32, start: i32, end: i32| (start - at).max(at - end + 1).max(0);
    let across = off(at.x, rect.loc.x, rect.right());
    let along = off(at.y, rect.loc.y, rect.bottom());
    let away = across.max(along);
    if away == 0 || away > REACH {
        return None;
    }
    // A small window's corners leave some of each side between them.
    let corner = |length: i32| CORNER.min(length / 4);
    let near = |at: i32, start: i32, end: i32, [low, high]: [u32; 2]| {
        let corner = corner(end - start);
        match () {
            () if at < start + corner => low,
            () if at >= end - corner => high,
            () => 0,
        }
    };
    let side = near(at.x, rect.loc.x, rect.right(), [LEFT_SIDE, RIGHT_SIDE]);
    let edge = near(at.y, rect.loc.y, rect.bottom(), [TOP, BOTTOM]);
    Some((away, side | edge))
}

impl Desktop {
    /// How far a point is beside a window, by which of its edges that can be
    /// moved, and the pointer's shape there.
    fn border_of(&self, window: WindowId, at: Point) -> Option<(i32, u32, u32)> {
        let target = self.target_of(window)?;
        let (away, edges) = beside(target.rect, at)?;
        let (wide, high) = self.layout.takes_sizes(window);
        let sides = if wide { LEFT_SIDE | RIGHT_SIDE } else { 0 };
        let edges = edges & (sides | if high { TOP | BOTTOM } else { 0 });
        Some((away, edges, shape_of(&target, edges)?))
    }

    /// The window whose border is at a point, by which edges, and the
    /// pointer's shape there. What is drawn over the windows is not asked
    /// after.
    fn border_at(&self, at: Point) -> Option<(WindowId, u32, u32)> {
        if self.locked || self.picking() || self.switcher.active() || self.zoomed_at(at) {
            return None;
        }
        let shown = self.layout.shown_on(self.monitors.at(at)?.name())?;
        let workspace = self.layout.workspace(shown)?;
        let on = self.window_at(at);
        let floats = workspace.floating().iter().rev().copied();
        for float in floats.filter(|&w| !self.layout.float_hidden(shown, w)) {
            if on == Some(float) {
                return None;
            }
            if let Some((_, edges, shape)) = self.border_of(float, at) {
                return Some((float, edges, shape));
            }
        }
        if on.is_some() {
            return None;
        }
        let tiles = workspace.columns().iter().flat_map(|c| c.windows());
        let near = tiles.filter_map(|&w| Some((w, self.border_of(w, at)?)));
        let (tile, (_, edges, shape)) = near.min_by_key(|(_, border)| border.0)?;
        Some((tile, edges, shape))
    }

    /// Whether a point is on a border, and so on no client's surface, as far
    /// as the windows go.
    pub fn on_border(&self, at: Point) -> bool {
        self.border_at(at).is_some()
    }

    /// The pointer's shape at a point where that is on a border.
    pub fn border_cursor(&self, at: Point) -> Option<u32> {
        let free = !self.on_popup && !self.pin_at(at) && self.drag_cursor().is_none();
        self.border_at(at).filter(|_| free).map(|b| b.2)
    }

    /// A button went down: whether that takes hold of a border.
    pub(super) fn press_border(&mut self, code: u32) -> bool {
        let at = self.pointer.filter(|&at| {
            let free = !self.on_popup && !self.pin_at(at) && self.drag_cursor().is_none();
            code == LEFT && free
        });
        let Some((window, edges, _)) = at.and_then(|at| self.border_at(at)) else {
            return false;
        };
        self.client_grab(window, LEFT, Some(edges));
        true
    }
}

#[cfg(test)]
mod tests;
