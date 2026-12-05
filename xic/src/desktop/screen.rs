//! The monitor: the backend's window in its own pixels, the scale, and the
//! logical size they give, which is all the layout and the clients know.

use layout::{Point, Size};

use super::Desktop;
use crate::backend::Event;
use crate::render::scale;

impl Desktop {
    /// The monitor's own pixels, place, scale and refresh rate: what clients
    /// are told of it.
    pub fn mode(&self) -> (Size, Point, u32, i32) {
        (self.window, self.origin, self.scale, self.refresh)
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    pub(super) fn resize(&mut self, window: Size) {
        self.window = window;
        self.fit();
    }

    /// Scales the monitor, in 120ths.
    pub fn set_scale(&mut self, scale: u32) {
        self.scale = scale.clamp(scale::ONE, scale::MOST);
        self.fit();
        self.dirty = true;
        self.settings_touched();
    }

    /// Gives the layout the logical size the window and the scale make.
    fn fit(&mut self) {
        let size = scale::logical_size(self.window, self.scale);
        if size == self.size {
            return;
        }
        let first = self.size == Size::default();
        (self.size, self.work) = (size, None);
        self.connect();
        if first {
            for _ in 0..self.options.demo {
                self.apply(layout::Action::OpenWindow);
            }
        }
    }

    /// A backend's event with its positions in logical pixels.
    pub fn in_logical(&self, event: Event) -> Event {
        match event {
            Event::Pointer { x, y } => Event::Pointer {
                x: scale::logical(x, self.scale),
                y: scale::logical(y, self.scale),
            },
            other => other,
        }
    }

    /// Where the pointer is in the window's own pixels.
    pub fn pointer_on_window(&self) -> Option<(i32, i32)> {
        let at = self.pointer?;
        let on = |v| scale::physical(v, self.scale);
        Some((on(at.x), on(at.y)))
    }
}
