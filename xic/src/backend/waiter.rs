//! A thread beside the loop: it blocks on whatever it is told to wait for
//! and says when that is over on an `eventfd` the loop watches. It sleeps
//! until told, and allocates nothing after it starts.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use super::{poll, priority};

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    /// How the last wait ended.
    succeeded: AtomicBool,
}

pub struct Waiter {
    /// Written to have the thread wait once.
    go: File,
    /// Written by the thread when a wait is over.
    done: File,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// A new `eventfd`.
pub(crate) fn event(flags: libc::c_int) -> io::Result<File> {
    // SAFETY: no addresses are passed.
    let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | flags) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new descriptor that is ours.
    Ok(File::from(unsafe { OwnedFd::from_raw_fd(raw) }))
}

/// Adds one to an event's count.
pub(crate) fn tell(mut event: &File) -> io::Result<()> {
    event.write_all(&1_u64.to_ne_bytes())
}

/// Takes an event's count, waiting for one if the event waits.
fn take(mut event: &File) -> io::Result<()> {
    event.read_exact(&mut [0; 8])
}

impl Waiter {
    /// Starts the thread; each [`Waiter::start`] has it call `wait` once,
    /// which says whether what it waited for happened.
    pub fn new(mut wait: impl FnMut() -> bool + Send + 'static) -> io::Result<Self> {
        let (go, done) = (event(0)?, event(libc::EFD_NONBLOCK)?);
        let shared = Arc::new(Shared::default());
        let (told, tells, state) = (go.try_clone()?, done.try_clone()?, Arc::clone(&shared));
        let thread = std::thread::Builder::new()
            .name("xic-gpu-wait".to_owned())
            .spawn(move || {
                let mut ahead = false;
                while take(&told).is_ok() && !state.stop.load(Ordering::SeqCst) {
                    // The loop waits on us: we are woken as soon as it is.
                    priority::follow(&mut ahead);
                    state.succeeded.store(wait(), Ordering::SeqCst);
                    if tell(&tells).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Waiter {
            go,
            done,
            shared,
            thread: Some(thread),
        })
    }

    /// Has the thread wait once. Not again before [`Waiter::finished`] has
    /// said that wait is over.
    pub fn start(&self) -> io::Result<()> {
        tell(&self.go)
    }

    /// Readable once the wait is over, until [`Waiter::finished`] takes it.
    pub fn done(&self) -> BorrowedFd<'_> {
        self.done.as_fd()
    }

    /// Whether the wait is over, and if so whether what was waited for
    /// happened. Never blocks.
    pub fn finished(&self) -> io::Result<Option<bool>> {
        if !poll::ready(self.done())? {
            return Ok(None);
        }
        take(&self.done)?;
        Ok(Some(self.shared.succeeded.load(Ordering::SeqCst)))
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        // A thread that cannot be told is left; one in a wait ends with it.
        if tell(&self.go).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::backend::poll::PollSet;

    const LIMIT: Duration = Duration::from_secs(1);

    /// A waiter whose waits end when the test says how.
    fn waiter() -> (Waiter, mpsc::Sender<bool>) {
        let (end, ended) = mpsc::channel();
        let waiter = Waiter::new(move || ended.recv_timeout(LIMIT).unwrap_or(false)).unwrap();
        (waiter, end)
    }

    fn over(waiter: &Waiter, limit: Duration) -> bool {
        let mut polled = PollSet::default();
        polled.watch(waiter.done(), false);
        polled.wait(Some(limit)).unwrap() == 1
    }

    #[test]
    fn a_wait_is_over_when_what_it_waits_for_is_and_not_before() {
        let (waiter, end) = waiter();
        assert!(!over(&waiter, Duration::ZERO), "idle until told");
        waiter.start().unwrap();
        assert!(!over(&waiter, Duration::ZERO));
        assert_eq!(waiter.finished().unwrap(), None);
        end.send(true).unwrap();
        assert!(over(&waiter, LIMIT));
        assert_eq!(waiter.finished().unwrap(), Some(true));
        assert!(!over(&waiter, Duration::ZERO), "taken");
        waiter.start().unwrap();
        end.send(false).unwrap();
        assert!(over(&waiter, LIMIT));
        assert_eq!(waiter.finished().unwrap(), Some(false), "it failed");
    }

    #[test]
    fn it_goes_cleanly_whether_idle_or_waiting() {
        let (idle, _end) = waiter();
        drop(idle);
        let (busy, end) = waiter();
        busy.start().unwrap();
        end.send(true).unwrap();
        drop(busy);
    }
}
