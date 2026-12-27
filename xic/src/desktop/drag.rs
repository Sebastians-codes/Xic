//! `Mod` and a button on a window drag it: the right one resizes it, the left
//! one moves a float or carries a tile elsewhere. The presses, motions and frames go to the
//! [`Grab`](super::grab::Grab), and what it asks goes to the layout. The clients hear nothing of it.

use layout::{Action, Placement, Point, WindowId};

use super::Desktop;
use super::grab::{LEFT, Press, RIGHT, Target};
use crate::input::bindings;
use crate::server::Order;

impl Desktop {
    /// The window a drag may be begun on at a point.
    fn target_at(&self, at: Point) -> Option<Target> {
        self.target_of(self.window_at(at)?)
    }

    fn target_of_small(&self, window: WindowId) -> Option<Target> {
        let target = self.target_of(window)?;
        let ws = self.layout.workspace_of(window)?;
        Some(Target {
            rect: self.layout.zoom(ws)?.rect(target.rect),
            zoomed: true,
            ..target
        })
    }

    /// Takes hold of a window the overview draws under the pointer, to carry
    /// it; false where there is none that may be.
    pub(super) fn grab_small(&mut self, button: u32) -> bool {
        let Some((at, monitor)) = self.pointer.zip(self.over) else {
            return false;
        };
        let target = self.overview_window(at);
        let Some(target) = target.and_then(|w| self.target_of_small(w)) else {
            return false;
        };
        let now = self.now;
        self.grab.press(button, target, at, monitor, now).is_some()
    }

    pub(super) fn target_of(&self, window: WindowId) -> Option<Target> {
        let placed = self.draggable(window)?;
        let workspace = self.layout.workspace(self.layout.workspace_of(window)?)?;
        let stacked = workspace.columns().iter().find_map(|column| {
            let row = column.windows().iter().position(|&w| w == window)?;
            Some((row, column.windows().len()))
        });
        let (row, rows) = stacked.unwrap_or((0, 1));
        let on = self.layout.workspace_of(window)?;
        let to_float = !placed.floating && self.clients.opens.floats(on);
        let loose = to_float.then(|| self.layout.float_size(window)).flatten();
        Some(Target {
            window,
            rect: placed.rect,
            floating: placed.floating,
            loose: loose.or_else(|| self.layout.loose_size(window)),
            zoomed: false,
            row,
            rows,
        })
    }

    /// A client's title bar or border was taken hold of. It has seen the
    /// press, so the server is to hear of the release, though the client, its
    /// pointer gone, does not.
    pub(super) fn client_grab(&mut self, window: WindowId, button: u32, edges: Option<u32>) {
        if self.locked || self.grab.window().is_some() {
            return;
        }
        let Some((at, monitor)) = self.pointer.zip(self.over) else {
            return;
        };
        if self.draggable(window).is_some() {
            self.end_gesture();
        }
        let Some(target) = self.target_of(window) else {
            return;
        };
        if !self.grab.take(button, target, edges, at, monitor) {
            return;
        }
        if self.layout.focus() != Some(window) {
            self.apply(Action::PointerFocus(window));
        }
        if target.floating {
            self.apply(Action::Raise(window));
        }
    }

    /// Where a window that may be dragged is: in sight and not fullscreen.
    fn draggable(&self, window: WindowId) -> Option<Placement> {
        let placed = self.layout.placement(window)?;
        (placed.on_screen && !placed.fullscreen).then_some(placed)
    }

    /// Whether a button event is a drag's, and so not the clients'.
    pub(super) fn drag_button(&mut self, code: u32, pressed: bool) -> bool {
        if !pressed {
            self.drag_placed();
            let click = self.grab.clicked_small(code);
            let (kept, last) = self.grab.release(code, self.now);
            if let Some(action) = last {
                self.apply(action);
            }
            if click && self.layout.overview_open() {
                self.overview_click();
            }
            return kept;
        }
        if self.grab.pressed(code) {
            return true;
        }
        let held = bindings::drag(self.held, self.options.alt_is_mod);
        if !held || self.locked || self.on_popup {
            return false;
        }
        let Some((at, monitor)) = self.pointer.zip(self.over) else {
            return false;
        };
        // What the fingers held settles first: the drag is of what is then
        // under the pointer.
        if matches!(code, LEFT | RIGHT) && self.target_at(at).is_some() {
            self.end_gesture();
        }
        let Some(target) = self.target_at(at) else {
            return false;
        };
        let now = self.now;
        let Some(press) = self.grab.press(code, target, at, monitor, now) else {
            return false;
        };
        // As any Mod bind: a game that holds the pointer lets go.
        self.order(Order::ReleaseHolds);
        if self.layout.focus() != Some(target.window) {
            self.apply(Action::PointerFocus(target.window));
        }
        if target.floating {
            self.apply(Action::Raise(target.window));
        }
        if let Press::Reset(action) = press {
            self.apply(action);
        }
        true
    }

    /// Tells the grab where its window is: the client may have made it another
    /// size since.
    fn drag_placed(&mut self) {
        let held = self.grab.window();
        if let Some(placed) = held.and_then(|w| self.layout.placement(w)) {
            self.grab.placed(placed.rect);
        }
    }

    pub(super) fn drag_motion(&mut self, at: Point) {
        let Some(monitor) = self.over else {
            return;
        };
        self.drag_placed();
        if let Some(action) = self.grab.motion(at, monitor) {
            self.apply(action);
            self.drag_at_edge();
        }
    }

    pub(super) fn drag_frame(&mut self, monitor: u32) {
        self.drag_placed();
        if let Some(action) = self.grab.frame(monitor) {
            self.apply(action);
            self.drag_at_edge();
        }
    }

    /// The strip's scrolling under a carried window, by the clock.
    pub(super) fn drag_due(&mut self) {
        if let Some(action) = self.grab.fire(self.now) {
            self.apply(action);
            self.drag_at_edge();
        }
    }

    fn drag_at_edge(&mut self) {
        let edge = self.layout.carry_edge().is_some();
        self.grab.at_edge(edge, self.now);
    }

    /// Ends a drag whose window went, left the screen or covers it.
    pub(super) fn drag_checked(&mut self) {
        let gone = self
            .grab
            .window()
            .is_some_and(|w| self.draggable(w).is_none());
        // What was taken from the overview goes back when that closes. A
        // window that may cover the monitor is drawn small in it like any.
        let closed = self.grab.holds_small() && !self.layout.overview_open();
        if gone || closed {
            self.cancel_drag();
        }
    }

    /// Ends a drag of the focused window where it is: what a bind then does
    /// to it is not undone by the pointer's next motion.
    pub(super) fn end_drag(&mut self) {
        let Some(window) = self.layout.focus() else {
            return;
        };
        self.drag_placed();
        if let Some(action) = self.grab.end(window) {
            self.apply(action);
        }
    }

    pub(super) fn cancel_drag(&mut self) {
        if let Some(action) = self.grab.cancel() {
            self.apply(action);
        }
    }

    /// The pointer's shape while it drags something: the clients then do not
    /// have it.
    pub fn drag_cursor(&self) -> Option<u32> {
        self.grab.cursor()
    }
}

#[cfg(test)]
mod tests;
