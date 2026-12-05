//! Children on their way out: killed, or about to end by themselves. The loop
//! collects each once its descriptor says it has ended, so that nothing ever
//! waits for a process.

use std::os::fd::AsFd;
use std::os::unix::process::ExitStatusExt;

use super::EventLoop;
use super::sources::Source;
use crate::backend::child::Child;
use crate::log::Level;

#[derive(Default)]
pub(super) struct Leaving(Vec<(&'static str, Child)>);

impl EventLoop {
    /// Collects `child`, known as `name`, when it has ended.
    pub(super) fn leave(&mut self, name: &'static str, child: Child) {
        self.leaving.0.push((name, child));
    }

    /// The names of the children not yet collected.
    pub fn leaving(&self) -> impl Iterator<Item = &'static str> {
        self.leaving.0.iter().map(|c| c.0)
    }

    fn collect(&mut self, at: usize) {
        let (name, child) = self.leaving.0.remove(at);
        match child.reap() {
            // Gone as it should be, or as we made it.
            Ok(status) if status.success() || status.signal() == Some(libc::SIGKILL) => {}
            Ok(status) => crate::log!(Level::Warn, "{name} ended: {status}"),
            Err(error) => crate::log!(Level::Warn, "{name} could not be collected: {error}"),
        }
    }
}

pub(super) const CHILDREN: Source = Source {
    watch: |event_loop| {
        for (_, child) in &event_loop.leaving.0 {
            event_loop.polled.watch(child.as_fd(), false);
        }
    },
    due: |_| None,
    ready: |event_loop, entries| {
        // Backwards, so that the earlier ones stay where they were watched.
        let first = entries.start;
        for entry in entries.rev() {
            if event_loop.polled.readable(entry) {
                event_loop.collect(entry - first);
            }
        }
    },
};
