//! What passes between the host compositor and the rest: what it said comes
//! in as inputs, and it is told what our clients did with the selections and
//! the pointer's looks.

use wire::proto::wp_cursor_shape_device_v1::shape::DEFAULT as DEFAULT_SHAPE;

use super::{Backend, EventLoop, Input};
use crate::backend::Event;
use crate::backend::fence::Timelines;
use crate::backend::nested::{FromHost, HostCursor};
use crate::backend::syncobj;
use crate::log::Level;
use crate::server::Cursor;

impl EventLoop {
    /// Reads the host and feeds what it said back in as inputs.
    pub(super) fn hear_host(&mut self) {
        let Backend::Nested(nested) = &mut self.backend else {
            return;
        };
        let mut heard = std::mem::take(&mut self.heard);
        if let Err(error) = nested.read(&mut heard) {
            crate::log!(Level::Error, "{error}");
            heard.push(Event::Closed);
        }
        let keymap = nested.take_keymap();
        let offer = nested.take_offer();
        let mut clipboard = std::mem::take(&mut self.from_host);
        nested.take_clipboard(&mut clipboard);
        if let Some((node, formats)) = offer {
            self.offer_dmabuf(node, formats);
            match syncobj::Device::open(node) {
                Ok(device) => self.use_timelines(Timelines::Kernel(device)),
                Err(error) => crate::log!(Level::Info, "no explicit sync for clients: {error}"),
            }
        }
        self.hear_renderer();
        if let Some((keymap, size)) = keymap {
            self.input(Input::Keymap(keymap, size));
        }
        for event in heard.drain(..) {
            self.input(Input::Backend(event));
        }
        self.heard = heard;
        for said in clipboard.drain(..) {
            self.input(match said {
                FromHost::Selection { board, types } => Input::HostSelection(board, types),
                FromHost::Wants { board, kind, into } => Input::HostWants(board, kind, into),
            });
        }
        self.from_host = clipboard;
    }

    /// Takes note of what the nested window's renderer can now do: it starts
    /// as the host is heard, and may give way to the CPU's at any picture.
    pub(super) fn hear_renderer(&mut self) {
        let Backend::Nested(nested) = &mut self.backend else {
            return;
        };
        if let Some(can) = nested.take_blurs() {
            self.input(Input::RendererBlurs(can));
        }
    }

    /// Passes on to the host what our clients did with the selections and
    /// the pointer's looks. Without a host the selection orders are kept.
    pub(super) fn tell_host(&mut self) {
        let Backend::Nested(nested) = &mut self.backend else {
            return;
        };
        let mut told = Ok(());
        for order in self.server.shared.boards.to_host.drain(..) {
            told = told.and_then(|()| nested.host_order(order));
        }
        if std::mem::take(&mut self.server.shared.cursor_changed) {
            let image = self.server.cursor_image(&mut self.cursor_pixels);
            let cursor = match (self.server.shared.cursor, image) {
                (Cursor::Hidden, _) => HostCursor::Hidden,
                (Cursor::Shape(shape), _) => HostCursor::Shape(shape),
                (Cursor::Surface { hotspot, .. }, Some(size)) => HostCursor::Image {
                    size,
                    hotspot,
                    pixels: &self.cursor_pixels,
                },
                _ => HostCursor::Shape(DEFAULT_SHAPE),
            };
            told = told.and_then(|()| nested.set_cursor(cursor));
        }
        let held = self.server.shared.held.map(|h| h.hold);
        // Letting go of a lock leaves the host's pointer where ours is.
        let at = self.desktop.pointer().map(|p| (p.x, p.y));
        told = told.and_then(|()| nested.hold_pointer(held, at));
        if let Err(error) = told {
            crate::log!(Level::Warn, "the host could not be told: {error}");
        }
    }

    /// Reads the cursor a client drew, as whatever displays it would.
    pub fn cursor_image(&mut self, into: &mut Vec<u32>) -> Option<(i32, i32)> {
        self.server.cursor_image(into)
    }
}
