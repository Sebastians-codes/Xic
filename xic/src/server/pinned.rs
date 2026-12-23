//! The pace of windows that only the pinned preview shows: told to draw, and
//! what they drew shown, by time and never by a monitor's refresh. One that
//! draws nothing arms no timer.

use std::time::Duration;

use super::Server;
use crate::config;
use crate::surface::fifo::Barrier;

#[derive(Debug, Default)]
pub struct Pace {
    /// Whether a window is pinned and drawing for the preview.
    pub on: bool,
    /// Whether one only the preview shows drew since the last picture of it.
    pub fresh: bool,
    /// When such a window was last told to draw.
    at: Option<Duration>,
}

impl Server {
    /// When such a window that waits to draw, or has drawn, is next due.
    pub fn pin_deadline(&self) -> Option<Duration> {
        let pace = &self.shared.pin;
        if !pace.on {
            return None;
        }
        let waiting = self.clients().any(|(_, c)| {
            let surfaces = &c.resources.surfaces;
            surfaces.iter().any(|(id, s)| {
                let waits = !s.current.frames.is_empty()
                    || !s.current.feedback.is_empty()
                    || s.current.barrier != Barrier::Clear;
                waits && surfaces.pinned_alone(id) && surfaces.visible(id)
            })
        });
        let due = || pace.at.map_or(Duration::ZERO, |at| at + config::PIN_EVERY);
        (waiting || pace.fresh).then(due)
    }

    /// Shows what they drew and tells them to draw, if it is time.
    pub fn pin_frames(&mut self) {
        let now = self.shared.now;
        if self.pin_deadline().is_none_or(|due| due > now) {
            return;
        }
        self.shared.pin.at = Some(now);
        self.shared.changed |= std::mem::take(&mut self.shared.pin.fresh);
        self.shared.frames += 1;
        self.every_client(|cx| {
            cx.resources.surfaces.pin_beat = true;
            // No display holds their picture to say when it was shown.
            let done = cx.fire(true);
            cx.resources.surfaces.pin_beat = false;
            done
        });
    }
}
