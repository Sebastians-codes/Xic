//! The pace of windows that no monitor shows but something else does, the
//! pinned preview or captures of the window alone: told to draw, and what
//! they drew shown, by time and never by a monitor's refresh. One that draws
//! nothing arms no timer.

use std::time::Duration;

use super::{Cx, Server, WindowRef};
use crate::config;
use crate::surface::SurfaceId;
use crate::surface::fifo::Barrier;

#[derive(Debug, Default)]
pub struct Pace {
    /// Whether a window is pinned and drawing for the preview.
    pub on: bool,
    /// Whether one the preview shows drew since the last picture of it.
    pub fresh: bool,
    /// The windows drawing for captures of them alone.
    captured: Vec<WindowRef>,
    /// Whether one of them drew since the last beat, and by the last one.
    drew: bool,
    drawn: bool,
    /// When such a window was last told to draw.
    at: Option<Duration>,
}

impl Pace {
    fn every(&self) -> Option<Duration> {
        match (self.captured.is_empty(), self.on) {
            (false, _) => Some(config::CAPTURED_EVERY),
            (true, true) => Some(config::PIN_EVERY),
            (true, false) => None,
        }
    }
}

impl Cx<'_> {
    /// A surface that no monitor shows has something new to show.
    pub fn drew_apart(&mut self, surface: SurfaceId) {
        let surfaces = &self.resources.surfaces;
        if let Some(root) = surfaces.get(surfaces.root(surface)) {
            self.shared.pin.fresh |= root.pinned;
            self.shared.pin.drew |= root.captured;
        }
    }
}

impl Server {
    /// When such a window that waits to draw, or has drawn, is next due.
    pub fn pin_deadline(&self) -> Option<Duration> {
        let pace = &self.shared.pin;
        let every = pace.every()?;
        let waiting = self.clients().any(|(_, c)| {
            let surfaces = &c.resources.surfaces;
            surfaces.iter().any(|(id, s)| {
                let waits = !s.current.frames.is_empty()
                    || !s.current.feedback.is_empty()
                    || s.current.barrier != Barrier::Clear;
                waits && surfaces.apart(id) && surfaces.visible(id)
            })
        });
        let due = || pace.at.map_or(Duration::ZERO, |at| at + every);
        (waiting || pace.fresh || pace.drew).then(due)
    }

    /// Shows what they drew and tells them to draw, if it is time.
    pub fn pin_frames(&mut self) {
        let now = self.shared.now;
        if self.pin_deadline().is_none_or(|due| due > now) {
            return;
        }
        let pace = &mut self.shared.pin;
        pace.at = Some(now);
        pace.drawn |= std::mem::take(&mut pace.drew);
        self.shared.changed |= std::mem::take(&mut pace.fresh);
        self.shared.frames += 1;
        self.every_client(|cx| {
            cx.resources.surfaces.pin_beat = true;
            // No display holds their picture to say when it was shown.
            let done = cx.fire(true);
            cx.resources.surfaces.pin_beat = false;
            done
        });
    }

    /// Whether a window captured alone that is out of sight has a new picture
    /// since the last call.
    pub fn take_drawn_apart(&mut self) -> bool {
        std::mem::take(&mut self.shared.pin.drawn)
    }

    /// Has just `windows` draw for captures of them alone, wherever they are.
    pub fn draw_for_captures(&mut self, windows: &[WindowRef]) {
        let mut before = std::mem::take(&mut self.shared.pin.captured);
        if before != windows {
            for &window in before.iter().filter(|w| !windows.contains(w)) {
                self.set_captured(window, false);
            }
            for &window in windows.iter().filter(|w| !before.contains(w)) {
                self.set_captured(window, true);
            }
            before.clear();
            before.extend_from_slice(windows);
        }
        self.shared.pin.captured = before;
    }

    fn set_captured(&mut self, window: WindowRef, on: bool) {
        self.on_client(window.client, |cx| {
            cx.draw_captured(window.xdg, on);
            Ok(())
        });
    }
}
