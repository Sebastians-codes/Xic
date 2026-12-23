//! Asked to end by a signal, xic leaves as when its window is closed, so
//! that what it made, its sockets first, goes with it.

use std::os::fd::AsFd;

use super::sources::Source;
use super::{EventLoop, Input};
use crate::backend::Event;
use crate::backend::signals::Signals;
use crate::log::Level;

impl EventLoop {
    /// Ends the loop, in order, when one of these arrives. Also while the
    /// session is locked: whoever may send them could as well kill us.
    pub fn end_on(&mut self, signals: Signals) {
        self.signals = Some(signals);
    }

    fn signalled(&mut self) {
        let Some(signals) = &self.signals else {
            return;
        };
        match signals.read() {
            Ok(Some(signal)) => {
                crate::log!(Level::Info, "ending on signal {signal}");
                self.keep_note();
                self.input(Input::Backend(Event::Closed));
            }
            Ok(None) => {}
            // Unreadable, it would be ready for ever.
            Err(error) => {
                crate::log!(Level::Error, "signals can no longer be read: {error}");
                self.signals = None;
            }
        }
    }
}

pub(super) const SIGNALS: Source = Source {
    inputs_only: false,
    closes: true,
    watch: |event_loop| {
        if let Some(signals) = &event_loop.signals {
            event_loop.polled.watch(signals.as_fd(), false);
        }
    },
    due: |_| None,
    ready: |event_loop, _| event_loop.signalled(),
};
