//! The pinned preview: a small live picture of one window in a corner of a
//! monitor, on every workspace. Which window and which corner, when it
//! shows and where; its drawing and its input are `draw` and `pointer`.

mod draw;
mod pointer;

use layout::{Point, Rect, Size, WindowId, Zoom};

use super::Desktop;
use super::monitors::Monitor;
use crate::config;
use crate::render::scene;
use crate::server::WindowRef;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Corner {
    right: bool,
    bottom: bool,
}

#[derive(Clone, Copy, Debug)]
struct Pinned {
    window: WindowId,
    /// The number of the monitor it is on.
    monitor: u32,
    /// The size it last had in the layout: in the scratchpad it has none,
    /// and keeps drawing at this one.
    size: Size,
}

#[derive(Debug)]
pub(in crate::desktop) struct Pin {
    on: Option<Pinned>,
    /// Where it goes: remembered from one pin to the next.
    corner: Corner,
    /// What of its monitor bar and dock leave, among all monitors.
    room: Option<Rect>,
    /// The client's window told to draw for it.
    peeked: Option<WindowRef>,
    /// Where it was drawn when last looked.
    drawn: Option<(u32, Rect)>,
    pointer: pointer::Held,
}

impl Default for Pin {
    fn default() -> Self {
        let corner = Corner {
            right: true,
            bottom: true,
        };
        Pin {
            on: None,
            corner,
            room: None,
            peeked: None,
            drawn: None,
            pointer: Default::default(),
        }
    }
}

impl Pin {
    pub fn closed(&mut self, window: WindowId) {
        if self.on.is_some_and(|p| p.window == window) {
            self.on = None;
        }
    }
}

fn inside(rect: Rect, at: Point) -> bool {
    (rect.loc.x..rect.right()).contains(&at.x) && (rect.loc.y..rect.bottom()).contains(&at.y)
}

/// The preview of a window of size `of`: its shape, in a box a fifth of the
/// monitor's size, in `corner` of `area`.
fn place(monitor: Size, area: Rect, of: Size, corner: Corner) -> Rect {
    let share = config::PIN_SHARE;
    let largest = Rect::new(0, 0, monitor.w / share, monitor.h / share);
    let whole = Rect::new(0, 0, of.w.max(1), of.h.max(1));
    let size = Zoom::fit(whole, largest).rect(whole).size;
    let margin = config::PIN_MARGIN;
    let x = match corner.right {
        true => area.right() - margin - size.w,
        false => area.loc.x + margin,
    };
    let y = match corner.bottom {
        true => area.bottom() - margin - size.h,
        false => area.loc.y + margin,
    };
    Rect::new(x, y, size.w, size.h)
}

impl Desktop {
    /// `Mod+P`: pins the focused window, or lets it go if it is the one.
    pub(super) fn toggle_pin(&mut self) {
        let Some(window) = self.layout.focus() else {
            return;
        };
        let Some(monitor) = self.focused_monitor().map(Monitor::number) else {
            return;
        };
        let again = self.pin.on.is_some_and(|p| p.window == window);
        let Some((_, rect)) = self.content_at(window) else {
            return;
        };
        let size = rect.size;
        self.pin.on = (!again).then_some(Pinned {
            window,
            monitor,
            size,
        });
        (self.dirty, self.changed) = (true, true);
    }

    /// The monitor the preview is on: the one it was pinned on, while that
    /// is there.
    fn pin_monitor(&self) -> Option<&Monitor> {
        let pinned = self.pin.on?;
        let own = self.monitors.there().find(|m| m.number() == pinned.monitor);
        own.or_else(|| self.focused_monitor())
    }

    /// The number of the monitor the preview shows on and where, among all
    /// monitors: none while its window is in sight there, or the monitor has
    /// an overview or a fullscreen window over everything, or is locked.
    pub fn pin_rect(&self) -> Option<(u32, Rect)> {
        let Pinned {
            window, size: had, ..
        } = self.pin.on?;
        let monitor = self.pin_monitor().filter(|_| !self.locked)?;
        let name = monitor.name();
        let small = self.layout.overview_progress(name).is_some();
        if small || scene::covers_top(&self.layout, name) {
            return None;
        }
        // None for one in the scratchpad, which is nowhere in sight.
        let placed = self.layout.placement(window);
        let shown = self.layout.shown_on(name);
        let here = shown.is_some() && self.layout.workspace_of(window) == shown;
        if here && placed.is_some_and(|p| p.on_screen) {
            return None;
        }
        let (origin, size) = (monitor.origin(), monitor.size());
        let whole = Rect::new(origin.x, origin.y, size.w, size.h);
        let room = self.pin.room.filter(|r| r.intersects(&whole));
        let at = place(
            size,
            room.unwrap_or(whole),
            self.content_at(window).map_or(had, |(_, rect)| rect.size),
            self.pin.corner,
        );
        Some(self.pin.pointer.carried(monitor.number(), at))
    }

    /// The connector of the monitor the preview needs the room of.
    pub fn pin_wants_room(&self) -> Option<&str> {
        self.pin_monitor().map(Monitor::connector)
    }

    pub fn set_pin_room(&mut self, room: Rect) {
        self.pin.room = Some(room);
    }

    /// Has the pinned window draw while the preview shows, and notes where
    /// it is for the picture and the shell. For after anything that may have
    /// changed either.
    pub fn follow_pin(&mut self) {
        let size = self.pin.on.and_then(|p| self.content_at(p.window));
        if let Some((pinned, (_, rect))) = self.pin.on.as_mut().zip(size) {
            pinned.size = rect.size;
        }
        let drawn = self.pin_rect();
        let window = drawn
            .and(self.pin.on)
            .and_then(|p| self.clients.of(p.window));
        if window != self.pin.peeked {
            if let Some(old) = self.pin.peeked {
                self.clients.pin(old, false);
            }
            if let Some(new) = window {
                self.clients.pin(new, true);
            }
            self.pin.peeked = window;
        }
        if drawn.is_none() {
            self.pin.pointer.forget();
        }
        if drawn != self.pin.drawn {
            self.pin.drawn = drawn;
            (self.dirty, self.changed) = (true, true);
        }
    }

    /// Whether the window the preview shows is one `hidden`.
    pub(super) fn pin_title_any(&self, hidden: impl Fn(WindowRef) -> bool) -> bool {
        let window = self.pin_strip().and(self.pin.on);
        let client = window.and_then(|p| self.clients.of(p.window));
        client.is_some_and(hidden)
    }
}
