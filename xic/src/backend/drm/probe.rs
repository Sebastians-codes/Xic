//! Probing off the loop. Asking the kernel to look at a connector anew takes
//! it a tenth of a second and more, so a thread that lives for one round of
//! them asks, and says on an `eventfd` that it is done.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

pub struct Probe {
    done: File,
    running: Option<JoinHandle<Duration>>,
}

#[allow(unsafe_code)]
fn eventfd() -> io::Result<OwnedFd> {
    // SAFETY: no pointers; a new descriptor that is ours alone if it is one.
    match unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) } {
        -1 => Err(io::Error::last_os_error()),
        // SAFETY: as above.
        fd => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
    }
}

impl Probe {
    pub fn new() -> io::Result<Self> {
        Ok(Probe {
            done: File::from(eventfd()?),
            running: None,
        })
    }

    /// Whether one is under way, or done and not taken yet.
    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    /// Has a thread do `ask`. Not while one is running.
    pub fn start(&mut self, ask: impl FnOnce() + Send + 'static) -> io::Result<()> {
        assert!(!self.running(), "one probe at a time");
        let mut tells = self.done.try_clone()?;
        let thread = std::thread::Builder::new().name("xic-probe".into());
        self.running = Some(thread.spawn(move || {
            let began = Instant::now();
            ask();
            let took = began.elapsed();
            if let Err(error) = tells.write_all(&1u64.to_ne_bytes()) {
                crate::log!(crate::log::Level::Warn, "a probe ends unsaid: {error}");
            }
            took
        })?);
        Ok(())
    }

    /// Readable once the probe is done, until [`Probe::finished`] takes it.
    pub fn done(&self) -> BorrowedFd<'_> {
        self.done.as_fd()
    }

    /// How long the probe that is done took, once.
    pub fn finished(&mut self) -> Option<Duration> {
        let mut said = [0; 8];
        self.done.read_exact(&mut said).ok()?;
        self.running.take()?.join().ok()
    }
}
