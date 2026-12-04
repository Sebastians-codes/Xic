//! `poll()` over a reused list of descriptors.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::Duration;

/// Whether reading `fd` would not wait. Allocates nothing.
pub fn ready(fd: BorrowedFd<'_>) -> io::Result<bool> {
    let mut entry = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one writable pollfd for the duration of the call.
    match unsafe { libc::poll(&raw mut entry, 1, 0) } {
        -1 => Err(io::Error::last_os_error()),
        found => Ok(found > 0),
    }
}

#[derive(Default)]
pub struct PollSet {
    entries: Vec<libc::pollfd>,
}

impl PollSet {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// How many descriptors are watched: the index the next one gets.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Watches `fd` for input, and for room to write if `writable`.
    pub fn watch(&mut self, fd: BorrowedFd<'_>, writable: bool) {
        self.add(fd, libc::POLLIN, writable);
    }

    /// Watches `fd` only for room to write if `writable`; a hang-up is told
    /// all the same.
    pub fn watch_unread(&mut self, fd: BorrowedFd<'_>, writable: bool) {
        self.add(fd, 0, writable);
    }

    fn add(&mut self, fd: BorrowedFd<'_>, mut events: libc::c_short, writable: bool) {
        if writable {
            events |= libc::POLLOUT;
        }
        self.entries.push(libc::pollfd {
            fd: fd.as_raw_fd(),
            events,
            revents: 0,
        });
    }

    /// Waits until something is ready or the timeout passes (`None`: forever)
    /// and returns how many are ready. A signal counts as none.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<usize> {
        let milliseconds = timeout.map_or(-1, |t| {
            i32::try_from(t.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
        });
        let count = self.entries.len() as libc::nfds_t;
        // SAFETY: `entries` is writable for `count` pollfds during the call.
        let ready = unsafe { libc::poll(self.entries.as_mut_ptr(), count, milliseconds) };
        if let Ok(ready) = usize::try_from(ready) {
            return Ok(ready);
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            io::ErrorKind::Interrupted => Ok(0),
            _ => Err(error),
        }
    }

    fn has(&self, index: usize, flags: libc::c_short) -> bool {
        self.entries
            .get(index)
            .is_some_and(|e| e.revents & flags != 0)
    }

    /// Whether reading would tell us something, a hang-up included.
    pub fn readable(&self, index: usize) -> bool {
        self.has(
            index,
            libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL,
        )
    }

    pub fn writable(&self, index: usize) -> bool {
        self.has(index, libc::POLLOUT)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn reports_what_is_ready() {
        let (mut a, b) = UnixStream::pair().unwrap();
        let mut set = PollSet::default();
        set.watch(b.as_fd(), false);
        assert_eq!(set.wait(Some(Duration::ZERO)).unwrap(), 0);
        assert!(!set.readable(0) && !set.writable(0));
        a.write_all(b"x").unwrap();
        set.clear();
        set.watch(b.as_fd(), true);
        assert_eq!(set.wait(Some(Duration::ZERO)).unwrap(), 1);
        assert!(set.readable(0) && set.writable(0));
        assert!(!set.readable(1));
    }
}
