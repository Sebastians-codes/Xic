//! The pointer and the preview: a click goes to its window, a drag takes it
//! to another corner, and no client gets the buttons.

use layout::{Action, Point, Rect};

use super::{Corner, Desktop, Pinned, inside};

const LEFT_BUTTON: u32 = 0x110;
/// Moved no further, a press and release are a click.
const SLACK: i32 = 8;

#[derive(Clone, Copy, Debug)]
struct Press {
    from: Point,
    at: Point,
    moved: bool,
}

#[derive(Debug, Default)]
pub(super) struct Held {
    /// The left button, down on the preview.
    press: Option<Press>,
    /// Buttons pressed on it: their release is no client's either.
    taken: Vec<u32>,
    /// The pointer is on it and nothing lies over it there.
    over: bool,
}

impl Held {
    /// The preview at `rect` on `monitor`, moved as far as it is dragged.
    pub fn carried(&self, monitor: u32, mut rect: Rect) -> (u32, Rect) {
        if let Some(press) = self.press.filter(|p| p.moved) {
            rect.loc.x += press.at.x - press.from.x;
            rect.loc.y += press.at.y - press.from.y;
        }
        (monitor, rect)
    }

    pub fn dragging(&self) -> bool {
        self.press.is_some_and(|p| p.moved)
    }

    pub fn forget(&mut self) {
        self.press = None;
    }
}

impl Desktop {
    /// Whether the preview is what `at` is on.
    pub fn pin_at(&self, at: Point) -> bool {
        self.pin_rect().is_some_and(|(_, r)| inside(r, at))
    }

    /// Whether a button is down on the preview.
    pub fn pin_held(&self) -> bool {
        self.pin.pointer.press.is_some()
    }

    pub fn set_on_pin(&mut self, over: bool) {
        self.pin.pointer.over = over;
    }

    /// Forgets the buttons held: their releases go elsewhere.
    pub(in crate::desktop) fn forget_pin_buttons(&mut self) {
        self.pin.pointer.forget();
        self.pin.pointer.taken.clear();
    }

    /// The pointer moved while the preview is held.
    pub(in crate::desktop) fn pin_motion(&mut self, at: Point) {
        let Some(press) = &mut self.pin.pointer.press else {
            return;
        };
        let far = (at.x - press.from.x).abs().max((at.y - press.from.y).abs()) > SLACK;
        press.moved |= far;
        press.at = at;
        self.dirty |= press.moved;
    }

    /// A button on the preview; whether it was taken.
    pub(in crate::desktop) fn pin_button(&mut self, code: u32, pressed: bool) -> bool {
        let held = &mut self.pin.pointer;
        if !pressed {
            let Some(at) = held.taken.iter().position(|&c| c == code) else {
                return false;
            };
            held.taken.swap_remove(at);
            if code == LEFT_BUTTON {
                self.pin_released();
            }
            return true;
        }
        held.taken.retain(|&c| c != code);
        let at = self.pointer.filter(|_| self.pin.pointer.over);
        let Some(at) = at.filter(|&at| self.pin_at(at)) else {
            return false;
        };
        self.pin.pointer.taken.push(code);
        if code == LEFT_BUTTON {
            let press = Press {
                from: at,
                at,
                moved: false,
            };
            self.pin.pointer.press = Some(press);
        }
        true
    }

    fn pin_released(&mut self) {
        let Some(Pinned { window, .. }) = self.pin.on else {
            return;
        };
        let dropped = self.pin_rect();
        let Some(press) = self.pin.pointer.press.take() else {
            return;
        };
        if !press.moved {
            return self.apply(Action::Activate(window));
        }
        if let Some((_, rect)) = dropped {
            self.drop_pin(press.at, rect);
        }
        (self.dirty, self.changed) = (true, true);
    }

    /// Puts the preview, let go at `rect` with the pointer at `at`, in the
    /// nearest corner of the monitor the pointer is on.
    fn drop_pin(&mut self, at: Point, rect: Rect) {
        let Some(monitor) = self.monitors.at(at) else {
            return;
        };
        let (number, origin, size) = (monitor.number(), monitor.origin(), monitor.size());
        let centre = (rect.loc.x + rect.size.w / 2, rect.loc.y + rect.size.h / 2);
        self.pin.corner = Corner {
            right: centre.0 >= origin.x + size.w / 2,
            bottom: centre.1 >= origin.y + size.h / 2,
        };
        if let Some(pinned) = &mut self.pin.on {
            pinned.monitor = number;
        }
    }
}
