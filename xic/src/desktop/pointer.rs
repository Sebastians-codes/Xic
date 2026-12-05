//! Focus follows the mouse, unless that is switched off, when a click gives
//! it. Only moving into another window changes focus, so a resting pointer
//! never takes it back from the keyboard, and the layout never scrolls for
//! the pointer. While a popup grab is open it is held: the
//! pointer may wander, and only a click outside the menu moves the focus.

use layout::{Action, Point, WindowId};

use super::Desktop;

impl Desktop {
    /// The window drawn at a point of the monitor.
    fn window_at(&self, at: Point) -> Option<WindowId> {
        let at = self.global(at);
        let shown = self.layout.active_workspace(&self.monitor)?;
        let columns = self.layout.workspace(shown)?.columns();
        let mut windows = columns.iter().flat_map(|c| c.windows());
        let found = windows.find(|&&window| {
            self.layout.placement(window).is_some_and(|p| {
                let r = p.rect;
                (r.loc.x..r.right()).contains(&at.x) && (r.loc.y..r.bottom()).contains(&at.y)
            })
        });
        found.copied()
    }

    /// Whether some client holds a popup grab.
    pub fn set_grabbed(&mut self, grabbed: bool) {
        self.grabbed = grabbed;
    }

    pub(super) fn pointer_moved(&mut self, x: i32, y: i32) {
        self.pointer = Some(Point { x, y });
        if self.follows_mouse && !self.on_popup && !self.grabbed {
            self.point(x, y);
        }
    }

    /// A button going down where moving gave no focus, while it is held by a
    /// grab or does not follow the mouse: the window it lands on gets it,
    /// which outside a menu also ends the grab.
    pub(super) fn pressed_to_focus(&mut self) {
        let held = self.grabbed || !self.follows_mouse;
        let outside = self.pointer.filter(|_| held && !self.on_popup);
        if let Some(at) = outside {
            self.hovered = None;
            self.point(at.x, at.y);
        }
    }

    fn point(&mut self, x: i32, y: i32) {
        let under = self.window_at(Point { x, y });
        if under == self.hovered {
            return;
        }
        self.hovered = under;
        if let Some(window) = under.filter(|&w| self.layout.focus() != Some(w)) {
            self.apply(Action::PointerFocus(window));
        }
    }
}
