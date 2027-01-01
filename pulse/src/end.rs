//! Ending a process or having it stand still, and only the one that was meant.

use std::io;
use std::path::Path;

use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};

use crate::read;

/// One process, named so that no other can be taken for it: its pid and when it began.
pub type Target = (i32, u64);

/// What is to become of a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// It may save and tidy up first.
    Ask,
    /// At once, whatever it is doing.
    Force,
    /// It stops where it is, and keeps what it has.
    Pause,
    /// It goes on.
    Resume,
}

/// Ends the process `pid` that began at `started`, by the `proc` folder, or has it stop or go on.
/// One that is gone counts as ended.
pub fn end(proc: &Path, pid: i32, started: u64, how: How) -> io::Result<()> {
    // 1 is what everything else runs under, and less than that names whole groups
    let pid = if pid > 1 { Pid::from_raw(pid) } else { None };
    let pid = pid.ok_or_else(|| io::Error::other("not a process that can be ended"))?;
    let held = match pidfd_open(pid, PidfdFlags::empty()) {
        Err(rustix::io::Errno::SRCH) => return Ok(()),
        held => held?,
    };
    // held first, compared then: from here on the pid can't become another's
    if read::started(proc, pid.as_raw_nonzero().get()) != Some(started) {
        return Ok(());
    }
    let signal = match how {
        How::Ask => Signal::TERM,
        How::Force => Signal::KILL,
        How::Pause => Signal::STOP,
        How::Resume => Signal::CONT,
    };
    let send = |signal| match pidfd_send_signal(&held, signal) {
        Err(rustix::io::Errno::SRCH) => Ok(()),
        sent => Ok(sent?),
    };
    send(signal)?;
    // one that stands still would hear of it only once it goes on
    let waits = how == How::Ask && read::paused(proc, pid.as_raw_nonzero().get());
    if waits { send(Signal::CONT) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_process_and_groups_are_never_ended() {
        for pid in [1, 0, -1, -500] {
            assert!(end(Path::new("/nowhere"), pid, 1, How::Ask).is_err(), "{pid}");
        }
    }
}
