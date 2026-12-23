//! `Mod` and the right button on a tile resize it: the presses, motions and
//! frames go to the [`Grab`](super::grab::Grab), and what it asks goes to the
//! layout. The clients hear nothing of it.

use layout::{Action, Point, WindowId};

use super::Desktop;
use super::grab::{Press, RIGHT, Tile};
use crate::input::bindings;
use crate::server::Order;

impl Desktop {
    /// The tile a drag may be begun on at a point.
    fn tile_at(&self, at: Point) -> Option<Tile> {
        let window = self.window_at(at)?;
        let rect = self.draggable(window)?;
        let workspace = self.layout.workspace(self.layout.workspace_of(window)?)?;
        workspace.columns().iter().find_map(|column| {
            let row = column.windows().iter().position(|&w| w == window)?;
            Some(Tile {
                window,
                rect,
                row,
                rows: column.windows().len(),
            })
        })
    }

    /// Where a window that may be dragged is: in sight and not fullscreen.
    fn draggable(&self, window: WindowId) -> Option<layout::Rect> {
        let placed = self.layout.placement(window)?;
        (placed.on_screen && !placed.fullscreen).then_some(placed.rect)
    }

    /// Whether a button event is a drag's, and so not the clients'.
    pub(super) fn drag_button(&mut self, code: u32, pressed: bool) -> bool {
        if !pressed {
            let (kept, last) = self.grab.release(code, self.now);
            if let Some(action) = last {
                self.apply(action);
            }
            return kept;
        }
        if self.grab.pressed(code) {
            return true;
        }
        let held = bindings::drag(self.held, self.options.alt_is_mod);
        if code != RIGHT || !held || self.locked || self.on_popup {
            return false;
        }
        let Some((at, monitor)) = self.pointer.zip(self.over) else {
            return false;
        };
        let Some(tile) = self.tile_at(at) else {
            return false;
        };
        // As any Mod bind: a game that holds the pointer lets go.
        self.order(Order::ReleaseHolds);
        if self.layout.focus() != Some(tile.window) {
            self.apply(Action::PointerFocus(tile.window));
        }
        if let Press::Reset(action) = self.grab.press(tile, at, monitor, self.now) {
            self.apply(action);
        }
        true
    }

    pub(super) fn drag_motion(&mut self, at: Point) {
        if let Some(action) = self.grab.motion(at) {
            self.apply(action);
        }
    }

    pub(super) fn drag_frame(&mut self, monitor: u32) {
        if let Some(action) = self.grab.frame(monitor) {
            self.apply(action);
        }
    }

    /// Ends a drag whose window went, left the screen or covers it.
    pub(super) fn drag_checked(&mut self) {
        let gone = self
            .grab
            .window()
            .is_some_and(|w| self.draggable(w).is_none());
        if gone {
            self.grab.cancel();
        }
    }

    pub(super) fn cancel_drag(&mut self) {
        self.grab.cancel();
    }

    /// The pointer's shape while it drags something: the clients then do not
    /// have it.
    pub fn drag_cursor(&self) -> Option<u32> {
        self.grab.cursor()
    }
}

#[cfg(test)]
mod tests;
