//! The signals that ask xic to end, `SIGTERM`, `SIGINT` and `SIGHUP`, as
//! something the loop reads: a handler counts them on an `eventfd`.
//!
//! No `signalfd`: that needs the signals blocked, which every program we
//! start would inherit. A handler is dropped by `exec` on its own, and holds
//! for every thread, a driver's own included.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicI32, Ordering};

const ENDING: [libc::c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// The descriptor the handler writes to; -1 while there is none.
static COUNT: AtomicI32 = AtomicI32::new(-1);
/// The number of the latest signal.
static LATEST: AtomicI32 = AtomicI32::new(0);

extern "C" fn on_signal(signal: libc::c_int) {
    // SAFETY: the location of this thread's errno, which what we interrupted
    // may be about to read.
    let errno = unsafe { *libc::__errno_location() };
    LATEST.store(signal, Ordering::SeqCst);
    let one = 1_u64.to_ne_bytes();
    // SAFETY: `write` is async-signal-safe; the buffer is ours. A descriptor
    // of -1 is refused, and a full count says enough already.
    unsafe { libc::write(COUNT.load(Ordering::SeqCst), one.as_ptr().cast(), one.len()) };
    // SAFETY: as above.
    unsafe { *libc::__errno_location() = errno };
}

/// Has `handler` take these signals from now on.
fn handle(handler: libc::sighandler_t) -> io::Result<()> {
    // SAFETY: sigaction is plain data; all zero is a valid empty value.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = handler;
    // What a signal interrupts goes on; `poll` returns whatever this says.
    // Each is taken once: should the loop be stuck, the same signal again
    // ends the process as it ever did.
    action.sa_flags = libc::SA_RESTART | libc::SA_RESETHAND;
    for signal in ENDING {
        // SAFETY: a complete action; the handler only does what a handler may.
        if unsafe { libc::sigaction(signal, &raw const action, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub struct Signals(File);

impl Signals {
    /// From now on the first of each of these signals no longer ends the
    /// process: it is to be read here. Only one of these can be taken at a time.
    pub fn take() -> io::Result<Self> {
        // SAFETY: no addresses are passed.
        let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new descriptor that is ours.
        let count = File::from(unsafe { OwnedFd::from_raw_fd(raw) });
        COUNT.store(count.as_raw_fd(), Ordering::SeqCst);
        let signals = Signals(count);
        handle(on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t)?;
        Ok(signals)
    }

    /// The number of a signal that has come since the last call, if one has.
    pub fn read(&self) -> io::Result<Option<i32>> {
        match (&self.0).read(&mut [0; 8]) {
            Ok(_) => Ok(Some(LATEST.load(Ordering::SeqCst))),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl AsFd for Signals {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        // The handler must not write to whatever gets this number next.
        // Nothing to do about a failure while going away.
        let _ = handle(libc::SIG_DFL);
        COUNT.store(-1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::{Command, Stdio};

    use super::*;
    use crate::backend::child::Child;

    /// What a program started now has of these signals blocked or caught.
    fn inherited() -> u64 {
        let name = format!("sigmask-{}", std::process::id());
        let path = std::env::current_exe().unwrap().with_extension(name);
        let mut command = Command::new("grep");
        command.args(["-E", "^Sig(Blk|Cgt|Ign)", "/proc/self/status"]);
        command.stdin(Stdio::null());
        command.stdout(fs::File::create(&path).unwrap());
        assert!(Child::spawn(command).unwrap().reap().unwrap().success());
        let said = fs::read_to_string(&path).unwrap();
        fs::remove_file(path).unwrap();
        let masks = said.lines().map(|line| {
            let mask = line.split_whitespace().nth(1).unwrap();
            u64::from_str_radix(mask, 16).unwrap()
        });
        let ours = ENDING.iter().fold(0, |all, s| all | 1 << (s - 1));
        masks.fold(0, |all, mask| all | mask) & ours
    }

    fn handled_by(signal: libc::c_int) -> libc::sighandler_t {
        // SAFETY: sigaction is plain data; all zero is a valid empty value.
        let mut now: libc::sigaction = unsafe { std::mem::zeroed() };
        // SAFETY: asks only, into a value that is ours.
        let asked = unsafe { libc::sigaction(signal, std::ptr::null(), &raw mut now) };
        assert_eq!(asked, 0);
        now.sa_sigaction
    }

    /// One test, as the handlers are the whole process's.
    #[test]
    fn a_signal_taken_is_read_once_and_started_programs_are_ended_by_it_as_ever() {
        let before = inherited();
        let signals = Signals::take().unwrap();
        assert_eq!(signals.read().unwrap(), None, "none has come");
        // SAFETY: a signal for this thread, which is now handled.
        assert_eq!(unsafe { libc::raise(libc::SIGHUP) }, 0);
        assert_eq!(signals.read().unwrap(), Some(libc::SIGHUP));
        assert_eq!(signals.read().unwrap(), None);
        // A loop that is stuck never reads it: the next one must end us.
        assert_eq!(handled_by(libc::SIGHUP), libc::SIG_DFL);
        assert_ne!(handled_by(libc::SIGTERM), libc::SIG_DFL, "not yet come");
        // Whatever whoever runs the tests ignores, we add nothing.
        assert_eq!(inherited(), before);
    }
}
