//! Tracing asked of a running xic (`xic trace SECONDS WHAT`): it ends by
//! itself, so that whoever asked can go away without leaving it on. Not
//! recorded, as it changes nothing of what xic does.

use std::time::Duration;

use super::EventLoop;
use super::sources::Source;
use crate::control::Trace;
use crate::log::{self, Level};

/// The trace under way.
#[derive(Debug)]
pub(super) struct Traced {
    until: Duration,
    what: Trace,
    /// Whether it was on already, by `XIC_DEBUG`: then it stays on.
    before: bool,
}

/// Switches a trace; whether it was on.
fn switch(what: Trace, on: bool) -> bool {
    match what {
        Trace::Frames => {
            let before = log::frame_trace();
            log::set_frame_trace(on);
            before
        }
        Trace::Latency => {
            let before = crate::latency::on();
            crate::latency::set(on);
            before
        }
    }
}

impl EventLoop {
    /// Traces `what` for so many seconds from now, in place of any other
    /// asked for before.
    pub(super) fn trace(&mut self, seconds: u32, what: Trace) {
        self.end_trace();
        crate::log!(Level::Info, "tracing {} for {seconds} s", what.name());
        self.traced = Some(Traced {
            until: self.now() + Duration::from_secs(seconds.into()),
            what,
            before: switch(what, true),
        });
    }

    fn end_trace(&mut self) {
        let Some(traced) = self.traced.take() else {
            return;
        };
        switch(traced.what, traced.before);
        crate::log!(Level::Info, "traced {}", traced.what.name());
    }
}

/// The end of a trace.
pub(super) const TRACED: Source = Source {
    inputs_only: true,
    closes: false,
    watch: |_| {},
    due: |event_loop| event_loop.traced.as_ref().map(|t| t.until),
    ready: |event_loop, _| event_loop.end_trace(),
};
