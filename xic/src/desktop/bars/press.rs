//! The pointer on a titlebar: it lights and presses the buttons, and drags
//! and maximizes the window by the rest.

use std::time::Duration;

use layout::{Action, Point, Rect, WindowId};

use super::super::Desktop;
use super::super::grab::{DOUBLE, LEFT};
use super::Button;
use super::look::buttons;
use crate::input::bindings;

#[derive(Debug, Default)]
pub(in crate::desktop) struct Pointer {
    /// The button it is on.
    pub over: Option<(WindowId, Button)>,
    /// The one it went down on, until it is let go of.
    pub down: Option<(WindowId, Button)>,
    /// The bar last pressed beside its buttons, and when.
    clicked: Option<(WindowId, Duration)>,
}

impl Desktop {
    /// The window whose titlebar is at a point, and where it lies. What is
    /// drawn over the windows is not asked after.
    fn bar_at(&self, at: Point) -> Option<(WindowId, Rect)> {
        if !self.clients.bars.on || self.locked || self.picking() || self.zoomed_at(at) {
            return None;
        }
        let window = self.window_at(at)?;
        let placed = self.layout.placement(window)?;
        let high = self.bar_over(window, placed.fullscreen);
        let Rect { loc, size } = placed.rect;
        let bar = Rect::new(loc.x, loc.y, size.w, high.min(size.h));
        (at.y < bar.bottom()).then_some((window, bar))
    }

    /// Whether a point is on a titlebar, and so on no client's surface, as
    /// far as the windows go.
    pub fn on_bar(&self, at: Point) -> bool {
        self.bar_at(at).is_some()
    }

    /// The bar the pointer is on, unless something else has it.
    fn bar_pointed(&self) -> Option<(WindowId, Rect, Point)> {
        let busy = self.on_popup || self.switcher.active() || self.drag_cursor().is_some();
        let at = self.pointer.filter(|_| !busy)?;
        if self.pin_at(at) {
            return None;
        }
        let (window, bar) = self.bar_at(at)?;
        Some((window, bar, at))
    }

    /// Lights the button the pointer has come to. For after anything that may
    /// have moved it or the windows.
    pub(in crate::desktop) fn follow_bar(&mut self) {
        if !self.clients.bars.on {
            return;
        }
        let over = self.bar_pointed().and_then(|(window, bar, at)| {
            let inside = |r: Rect| (r.loc.x..r.right()).contains(&at.x);
            let mut all = buttons(bar);
            all.find(|b| inside(b.1)).map(|b| (window, b.0))
        });
        let pointer = &mut self.clients.bars.pointer;
        if over != std::mem::replace(&mut pointer.over, over) {
            self.dirty = true;
        }
    }

    /// A mouse button on a titlebar. It is the server's too, which knows of
    /// no surface there: a click ends what a click outside ends.
    pub(in crate::desktop) fn bar_button(&mut self, code: u32, pressed: bool) {
        if code != LEFT || !self.clients.bars.on {
            return;
        }
        let pointer = &mut self.clients.bars.pointer;
        let (down, over) = (pointer.down.take(), pointer.over);
        if !pressed {
            self.dirty |= down.is_some();
            if let Some((window, button)) = down.filter(|_| down == over) {
                self.press_bar(window, button);
            }
            return;
        }
        // With Mod down it is a drag like any.
        if bindings::drag(self.held, self.options.alt_is_mod) {
            return;
        }
        let Some((window, ..)) = self.bar_pointed() else {
            return;
        };
        if self.layout.focus() != Some(window) {
            self.apply(Action::PointerFocus(window));
        }
        if over.is_some() {
            self.clients.bars.pointer.down = over;
            self.dirty = true;
            return;
        }
        let pointer = &mut self.clients.bars.pointer;
        let before = pointer.clicked.replace((window, self.now));
        let again = |(w, at): (WindowId, Duration)| w == window && self.now < at + DOUBLE;
        if before.is_some_and(again) {
            pointer.clicked = None;
            return self.press_bar(window, Button::Maximize);
        }
        self.client_grab(window, LEFT, None);
    }

    fn press_bar(&mut self, window: WindowId, button: Button) {
        match button {
            Button::Minimize => self.apply(Action::Minimize(window)),
            Button::Maximize => {
                self.apply(Action::Activate(window));
                self.apply(Action::TogglePinFull);
            }
            Button::Close => self.close_window(window),
        }
    }
}
