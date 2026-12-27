//! Focus follows the mouse, unless that is switched off, when a click gives
//! it. Only moving into another window changes focus, so a resting pointer
//! never takes it back from the keyboard, and the layout scrolls for the
//! pointer only to a window that is fullscreen or pinned to full width, which
//! it shows whole. While a popup grab is open it is held: the pointer may
//! wander, and only a click outside the menu moves the focus.

use layout::{Action, Point, Rect, WindowId};

use super::Desktop;

impl Desktop {
    /// The window drawn at a point among the monitors.
    pub(super) fn window_at(&self, at: Point) -> Option<WindowId> {
        let monitor = self.monitors.at(at)?;
        let shown = self.layout.shown_on(monitor.name())?;
        self.layout.window_at(shown, at)
    }

    /// Whether a point is on none of the clients' windows though they are
    /// there: the overview draws them elsewhere, and what is around them,
    /// their bars and borders, is ours.
    pub fn takes(&self, at: Point) -> bool {
        self.zoomed_at(at) || self.on_bar(at) || self.on_border(at)
    }

    /// Whether some client holds a popup grab.
    pub fn set_grabbed(&mut self, grabbed: bool) {
        self.grabbed = grabbed;
    }

    /// Whether moving the mouse gives the focus as things are.
    pub fn mouse_gives_focus(&self) -> bool {
        let held = self.grabbed || self.pin_held() || self.drag_cursor().is_some();
        self.follows_mouse && !held && !self.switcher.active()
    }

    pub(super) fn lose_pointer(&mut self) {
        self.cancel_drag();
        (self.pointer, self.over, self.hovered) = (None, None, None);
        self.shown.forget_buttons();
        self.forget_pin_buttons();
        self.follow_bar();
    }

    pub(super) fn pointer_moved(&mut self, x: i32, y: i32) {
        let at = Point { x, y };
        let on = self.monitors.at(at).map(super::Monitor::number);
        let entered = on != std::mem::replace(&mut self.over, on);
        self.pointer = Some(at);
        if self.pin_held() {
            return self.pin_motion(at);
        }
        if self.drag_cursor().is_some() {
            return self.drag_motion(at);
        }
        // Drawn small, no window is where the layout has it.
        if !self.follows_mouse || self.on_popup || self.grabbed || self.zoomed_at(at) {
            return;
        }
        // No focus is given while choosing with Alt+Tab, which is not to be
        // overtaken; where the pointer got to is noted, so that resting
        // there takes none afterwards either.
        if self.switcher.active() {
            self.hovered = self.window_at(at);
            return;
        }
        if entered {
            self.focus_under(at);
        }
        // Nor to a window only sliding past on its way elsewhere: a hand on
        // the mouse must not take back what a key chose. It is asked again at
        // the next motion.
        let under = self.window_at(at);
        let inside =
            |r: Rect| (r.loc.x..r.right()).contains(&at.x) && (r.loc.y..r.bottom()).contains(&at.y);
        let passing = |w| !self.layout.resting(w).is_some_and(inside);
        if under == self.hovered || !under.is_some_and(passing) {
            self.point(under);
        }
    }

    /// A button going down where moving gave no focus, while it is held by a
    /// grab or does not follow the mouse: the window it lands on gets it,
    /// which outside a menu also ends the grab.
    pub(super) fn pressed_to_focus(&mut self) {
        let pointed = self.pointer.filter(|_| !self.on_popup);
        if let Some(window) = pointed.and_then(|at| self.window_at(at))
            && self.layout.is_floating(window)
        {
            self.apply(Action::Raise(window));
        }
        let held = self.grabbed || !self.follows_mouse;
        let outside = self.pointer.filter(|_| held && !self.on_popup);
        if let Some(at) = outside {
            self.hovered = None;
            self.focus_under(at);
            self.point(self.window_at(at));
        }
    }

    /// The monitor a point is on takes the focus, also with no window there.
    fn focus_under(&mut self, at: Point) {
        let Some(name) = self.monitors.at(at).map(|m| m.name().clone()) else {
            return;
        };
        let focused = self.layout.focused_info().map(|i| &i.connector);
        if focused != Some(&name.connector) {
            self.apply(Action::FocusMonitor(name));
        }
    }

    /// The pointer is over `under` now.
    fn point(&mut self, under: Option<WindowId>) {
        if under == self.hovered {
            return;
        }
        self.hovered = under;
        // Also onto the focused one while a waiting window has the keyboard.
        let elsewhere = self.clients.settling.keyboard.is_some();
        if let Some(window) = under.filter(|&w| elsewhere || self.layout.focus() != Some(w)) {
            self.apply(Action::PointerFocus(window));
        }
    }
}
