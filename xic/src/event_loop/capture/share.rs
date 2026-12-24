//! Sharing with other programs, between the server, which hears who asks, and
//! the desktop, which has the user pick a screen or a window; and what a
//! window captured alone needs: that it draws wherever it is, and that its
//! pictures are as large as it.

use layout::WindowId;

use crate::desktop::Desktop;
use crate::desktop::sharing::{Shared, Wanted};
use crate::event_loop::EventLoop;
use crate::server::capture::Picked;

/// How large the pictures of `window` are: as it is, and no larger than its
/// monitor.
fn pixels(desktop: &Desktop, window: WindowId) -> Option<(i32, i32)> {
    let size = desktop.window_pixels(window)?.size;
    let monitor = desktop.monitor_of(window)?;
    let most = desktop.monitor(monitor)?.window();
    let side = |of: i32, most: i32| of.min(most).max(1);
    Some((side(size.w, most.w), side(size.h, most.h)))
}

impl EventLoop {
    /// Passes on what the user picked and has them asked what is asked next.
    pub(in crate::event_loop) fn follow_questions(&mut self) {
        // Asked for by a program that does not wait any more.
        let asked = self.desktop.share_asked();
        if asked.is_some() && asked != self.server.question().map(|q| q.key) {
            self.desktop.cancel_picking();
        }
        while let Some((key, shared)) = self.desktop.take_shared() {
            let picked = shared.and_then(|s| self.picked(s));
            self.server.answer_question(key, picked);
        }
        let Some(question) = self.server.question() else {
            return;
        };
        if self.server.locked() {
            let key = question.key;
            return self.server.answer_question(key, None);
        }
        if !self.desktop.picking() {
            self.desktop.ask_to_share(Wanted {
                key: question.key,
                screens: question.kinds.screens,
                windows: question.kinds.windows,
                app: question.app.clone(),
            });
        }
    }

    fn picked(&self, shared: Shared) -> Option<Picked> {
        Some(match shared {
            Shared::Monitor(number) => {
                let monitor = self.desktop.monitor(number)?;
                Picked::Output(self.server.output_global(monitor.connector())?)
            }
            Shared::Window(window) => Picked::Window {
                window,
                size: self.desktop.layout().placement(window)?.rect.size,
                pixels: pixels(&self.desktop, window)?,
            },
        })
    }

    /// Has the pictures of windows captured alone follow their size, but not
    /// at every step of a drag, nor while they are put away.
    pub(super) fn size_captured(&mut self) {
        let (desktop, dragged) = (&self.desktop, self.server.shared.paced);
        self.server.size_alone(|window, had| {
            let now = pixels(desktop, window).filter(|_| !dragged);
            desktop.has_window(window).then(|| now.unwrap_or(had))
        });
    }

    /// Has the windows captured alone draw, and no others for that.
    pub(in crate::event_loop) fn follow_captured(&mut self) {
        let mut windows = std::mem::take(&mut self.capturing.windows);
        windows.clear();
        for window in self.server.captured_alone() {
            if let Some(client) = self.desktop.client_of(window)
                && !windows.contains(&client)
            {
                windows.push(client);
            }
        }
        self.server.draw_for_captures(&windows);
        self.capturing.windows = windows;
    }
}
