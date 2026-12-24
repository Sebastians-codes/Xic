//! Programs that are shown less than a monitor: xic's own recorder, of which
//! xic knows what it is to record. It captures the monitor as any program
//! does, and what it gets is the part, or the window, chosen for it.

use layout::{Rect, WindowId};

use super::Captures;
use crate::server::shared::Shared;
use crate::server::{ClientId, Server};

/// What is seen instead of a whole monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// This part of it, in its own pixels.
    Region(Rect),
    /// This window alone, wherever it goes and whatever lies over it.
    Window(WindowId),
}

/// The pictures keep their size whatever becomes of what is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub seen: Seen,
    pub size: (i32, i32),
}

impl Captures {
    pub(super) fn view(&self, client: ClientId) -> Option<View> {
        let mut views = self.views.iter();
        views.find(|v| v.0 == client).map(|v| v.1)
    }
}

impl Shared {
    /// How large `client`'s captures of the monitor are, in pixels.
    pub(super) fn capture_size(&self, client: ClientId, output: u32) -> Option<(i32, i32)> {
        let whole = self.outputs.get(output)?.info.window;
        let size = self.captures.view(client).map_or(whole, |v| v.size);
        (size.0 > 0 && size.1 > 0).then_some(size)
    }
}

impl Server {
    /// `client`'s captures show only this from now on.
    pub fn show_only(&mut self, client: ClientId, view: View) {
        let views = &mut self.shared.captures.views;
        views.retain(|v| v.0 != client);
        views.push((client, view));
    }
}
