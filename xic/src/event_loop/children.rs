//! Children on their way out: killed, or about to end by themselves. The loop
//! collects each once its descriptor says it has ended, so that nothing ever
//! waits for a process.

use std::os::fd::AsFd;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

use super::EventLoop;
use super::sources::Source;
use crate::backend::child::Child;
use crate::log::Level;

#[derive(Default)]
pub(super) struct Leaving(Vec<Left>);

struct Left {
    name: &'static str,
    child: Child,
    /// We killed it, so an end of its own came before that.
    killed: bool,
}

impl EventLoop {
    /// Collects `child`, known as `name`, when it has ended.
    pub(super) fn leave(&mut self, name: &'static str, child: Child) {
        self.leaving.0.push(Left {
            name,
            child,
            killed: false,
        });
    }

    /// Kills `child`, known as `name`, and collects it once it has ended.
    pub(super) fn end(&mut self, name: &'static str, mut child: Child) {
        child.kill();
        self.leaving.0.push(Left {
            name,
            child,
            killed: true,
        });
    }

    /// The names of the children not yet collected.
    pub fn leaving(&self) -> impl Iterator<Item = &'static str> {
        self.leaving.0.iter().map(|c| c.name)
    }

    fn collect(&mut self, at: usize) {
        let Left {
            name,
            child,
            killed,
        } = self.leaving.0.remove(at);
        match child.reap() {
            Ok(status) if !telling(status, killed) => {}
            Ok(status) => crate::log!(Level::Warn, "{name} ended: {status}"),
            Err(error) => crate::log!(Level::Warn, "{name} could not be collected: {error}"),
        }
    }
}

/// Whether an end is worth a line: not one as it should be, nor one we made.
/// One we `killed` that had ended by itself before is, however well: it was
/// wanted to go on, and only this says that it did not.
fn telling(status: ExitStatus, killed: bool) -> bool {
    match killed {
        true => status.signal() != Some(libc::SIGKILL),
        false => !status.success(),
    }
}

pub(super) const CHILDREN: Source = Source {
    inputs_only: false,
    closes: true,
    watch: |event_loop| {
        for Left { child, .. } in &event_loop.leaving.0 {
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

#[cfg(test)]
mod tests {
    use super::*;

    const EXITED_0: i32 = 0;
    const EXITED_1: i32 = 1 << 8;

    #[test]
    fn accepts_as_worth_a_line_what_ended_by_itself_before_we_killed_it() {
        assert!(telling(ExitStatus::from_raw(EXITED_0), true));
        assert!(telling(ExitStatus::from_raw(EXITED_1), true));
        assert!(telling(ExitStatus::from_raw(EXITED_1), false));
        assert!(telling(ExitStatus::from_raw(libc::SIGKILL), false));
    }

    #[test]
    fn rejects_a_good_end_and_our_own_killing() {
        assert!(!telling(ExitStatus::from_raw(EXITED_0), false));
        assert!(!telling(ExitStatus::from_raw(libc::SIGKILL), true));
    }
}
