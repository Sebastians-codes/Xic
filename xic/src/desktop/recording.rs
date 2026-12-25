//! The recorder's key: what a press of it means as things are, and what is to
//! be recorded. Recording it is `event_loop/recorder.rs`'s.

use std::time::Duration;

use layout::{Rect, WindowId};

use super::Desktop;
use super::picking::{Purpose, on_monitor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recorded {
    Monitor(u32),
    /// A place among the monitors, all of it on this one.
    Region {
        monitor: u32,
        rect: Rect,
    },
    Window(WindowId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Start(Recorded),
    /// All sound, and nothing to be seen.
    Sound,
    Stop,
}

#[derive(Debug, Default)]
pub(super) struct Recording {
    asked: Option<Ask>,
    /// Since when something is being recorded.
    since: Option<Duration>,
}

impl Desktop {
    /// The key, or the shell's word for it: ends what is being recorded. Else
    /// the user picks what is to be, every time and over a game too.
    pub(super) fn toggle_recording(&mut self) {
        if self.recording.since.is_some() {
            self.recording.asked = Some(Ask::Stop);
            return;
        }
        match self.picking() {
            true => self.cancel_picking(),
            false => self.open_picker(Purpose::Record),
        }
    }

    pub(super) fn record(&mut self, what: Recorded) {
        self.recording.asked = Some(Ask::Start(what));
    }

    pub(super) fn record_sound(&mut self) {
        self.recording.asked = Some(Ask::Sound);
    }

    /// What was asked since the last call.
    pub fn take_record_ask(&mut self) -> Option<Ask> {
        self.recording.asked.take()
    }

    /// Something is recorded from now on, or nothing any more.
    pub fn set_recording(&mut self, on: bool) {
        self.recording.since = on.then_some(self.now);
        self.changed = true;
    }

    /// Since when something is being recorded.
    pub fn recording_since(&self) -> Option<Duration> {
        self.recording.since
    }

    /// The monitor `window` is on.
    pub fn monitor_of(&self, window: WindowId) -> Option<u32> {
        let placement = self.layout.placement(window)?;
        let on = self.layout.monitor_info(placement.monitor)?;
        Some(self.monitors.named(&on.connector)?.number())
    }

    /// Where `window` is on its monitor, in the monitor's pixels.
    pub fn window_pixels(&self, window: WindowId) -> Option<Rect> {
        let monitor = self.monitor(self.monitor_of(window)?)?;
        let rect = self.layout.placement(window)?.rect;
        Some(on_monitor(rect, monitor.origin(), monitor.scale()))
    }

    /// Whether the pointer is over `window` and nothing of another is
    /// between them.
    pub fn pointer_over(&self, window: WindowId) -> bool {
        self.pointer.and_then(|at| self.window_at(at)) == Some(window)
    }
}
