//! The pace of windows that only the pinned preview shows: told to draw by
//! time, never by a monitor's refresh, so that no monitor is shown again for
//! them. One that draws nothing arms no timer.

use std::time::Duration;

use super::Server;
use crate::config;
use crate::surface::fifo::Barrier;

impl Server {
    /// When such a window that waits to draw is next told to.
    pub fn pin_deadline(&self) -> Option<Duration> {
        let waiting = self.clients().any(|(_, c)| {
            let surfaces = &c.resources.surfaces;
            surfaces.iter().any(|(id, s)| {
                let waits = !s.current.frames.is_empty()
                    || !s.current.feedback.is_empty()
                    || s.current.barrier != Barrier::Clear;
                waits && surfaces.pinned_alone(id) && surfaces.visible(id)
            })
        });
        let last = self.shared.pinned_at;
        waiting.then(|| last.map_or(Duration::ZERO, |at| at + config::PIN_EVERY))
    }

    /// Tells them, if it is time.
    pub fn pin_frames(&mut self) {
        let now = self.shared.now;
        if self.pin_deadline().is_none_or(|due| due > now) {
            return;
        }
        self.shared.pinned_at = Some(now);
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
