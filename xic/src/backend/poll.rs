//! Waiting for a list of descriptors, reused: with `poll()`, or, for the
//! loop's, with what is kept in the kernel between waits (`kept.rs`).

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::time::Duration;

mod kept;

use kept::Kept;

use crate::log::Level;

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

/// Has writing to `fd`, or reading, fail rather than wait.
pub fn never_wait(fd: BorrowedFd<'_>) -> io::Result<()> {
    let raw = fd.as_raw_fd();
    // SAFETY: reads and sets the flags of an open descriptor.
    let done = unsafe {
        match libc::fcntl(raw, libc::F_GETFL) {
            -1 => -1,
            flags => libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK),
        }
    };
    match done {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// `timeout` as the kernel takes it, never less.
fn milliseconds(timeout: Option<Duration>) -> libc::c_int {
    timeout.map_or(-1, |t| {
        i32::try_from(t.as_nanos().div_ceil(1_000_000)).unwrap_or(i32::MAX)
    })
}

#[derive(Default)]
pub struct PollSet {
    entries: Vec<libc::pollfd>,
    /// Of each, whether it is closed without a word.
    fleeting: Vec<bool>,
    kept: Option<Kept>,
}

impl PollSet {
    /// One that keeps its descriptors with the kernel, where it can.
    pub fn keeping() -> Self {
        PollSet {
            entries: Vec::new(),
            fleeting: Vec::new(),
            kept: Kept::new().ok(),
        }
    }

    /// `wait`, by one that is `keeping`; `same` says no descriptor but
    /// the fleeting ones was closed since the last.
    pub fn wait_kept(&mut self, timeout: Option<Duration>, same: bool) -> io::Result<usize> {
        let Some(kept) = &mut self.kept else {
            return self.wait(timeout);
        };
        match kept.wait(&mut self.entries, &self.fleeting, same, timeout) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(0),
            Err(error) => {
                crate::log!(Level::Warn, "waiting with poll() from now on: {error}");
                // There are files it does not take, and `poll()` does.
                self.kept = None;
                self.wait(timeout)
            }
            ready => ready,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.fleeting.clear();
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
        self.fleeting.push(false);
    }

    /// Watches `fd` for input, one that whoever has it may close, and give its
    /// number to another, at any time.
    pub fn watch_fleeting(&mut self, fd: BorrowedFd<'_>) {
        self.add(fd, libc::POLLIN, false);
        self.fleeting.pop();
        self.fleeting.push(true);
    }

    /// Waits until something is ready or the timeout passes (`None`: forever)
    /// and returns how many are ready. A signal counts as none.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<usize> {
        let count = self.entries.len() as libc::nfds_t;
        // SAFETY: `entries` is writable for `count` pollfds during the call.
        let ready = unsafe { libc::poll(self.entries.as_mut_ptr(), count, milliseconds(timeout)) };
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
    use std::os::fd::{AsFd, FromRawFd, OwnedFd};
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

    /// Whether a kept set with only `fd` finds it ready.
    fn kept_ready(set: &mut PollSet, fd: BorrowedFd<'_>, same: bool) -> bool {
        set.clear();
        set.watch(fd, false);
        set.wait_kept(Some(Duration::ZERO), same).unwrap() == 1 && set.readable(0)
    }

    #[test]
    fn a_kept_set_tells_what_poll_does_again_and_again() {
        let (mut a, b) = UnixStream::pair().unwrap();
        let mut set = PollSet::keeping();
        assert!(!kept_ready(&mut set, b.as_fd(), false));
        a.write_all(b"x").unwrap();
        for same in [true, true, false] {
            assert!(kept_ready(&mut set, b.as_fd(), same));
        }
        set.clear();
        set.watch(b.as_fd(), true);
        assert_eq!(set.wait_kept(Some(Duration::ZERO), true).unwrap(), 1);
        assert!(set.readable(0) && set.writable(0));
        assert!(set.kept.is_some());
    }

    /// Gives `number`, which keeps owning itself, to the file of `file`.
    fn renumber(file: BorrowedFd<'_>, number: BorrowedFd<'_>) {
        let (from, to) = (file.as_raw_fd(), number.as_raw_fd());
        // SAFETY: both are open, and `number` still owns its number after.
        assert!(unsafe { libc::dup3(from, to, libc::O_CLOEXEC) } >= 0);
    }

    /// Other tests of this process start programs, which would be given what
    /// is left open to `exec`.
    #[test]
    fn a_number_given_to_another_file_still_closes_on_exec() {
        let (_a, b) = UnixStream::pair().unwrap();
        let (_c, d) = UnixStream::pair().unwrap();
        renumber(d.as_fd(), b.as_fd());
        // SAFETY: reads one flag of our own descriptor.
        let flags = unsafe { libc::fcntl(b.as_raw_fd(), libc::F_GETFD) };
        assert_eq!(flags, libc::FD_CLOEXEC);
    }

    #[test]
    fn a_kept_set_follows_a_number_to_the_file_it_now_is() {
        let mut set = PollSet::keeping();
        let (_a, b) = UnixStream::pair().unwrap();
        assert!(!kept_ready(&mut set, b.as_fd(), false));
        let (mut c, d) = UnixStream::pair().unwrap();
        c.write_all(b"x").unwrap();
        // The same number, for another file.
        renumber(d.as_fd(), b.as_fd());
        assert!(kept_ready(&mut set, b.as_fd(), false));
    }

    #[test]
    fn a_file_closed_here_and_given_the_same_number_again_is_watched() {
        let mut set = PollSet::keeping();
        let (mut a, b) = UnixStream::pair().unwrap();
        let fleeting = |set: &mut PollSet, fd: BorrowedFd<'_>| {
            set.clear();
            set.watch_fleeting(fd);
            set.wait_kept(Some(Duration::ZERO), true).unwrap() == 1 && set.readable(0)
        };
        // A number of our own choosing, so that no other test is given it.
        let number = 900;
        // SAFETY: `b` is open, and `number` is nobody's.
        let again = || unsafe {
            let made = libc::dup3(b.as_raw_fd(), number, libc::O_CLOEXEC);
            assert_eq!(made, number);
            OwnedFd::from_raw_fd(number)
        };
        let first = again();
        assert!(!fleeting(&mut set, first.as_fd()));
        drop(first);
        set.clear();
        assert_eq!(set.wait_kept(Some(Duration::ZERO), true).unwrap(), 0);
        let second = again();
        assert!(!fleeting(&mut set, second.as_fd()));
        a.write_all(b"x").unwrap();
        assert!(fleeting(&mut set, second.as_fd()));
        assert!(set.kept.is_some(), "gave up on epoll");
    }

    #[test]
    fn a_file_closed_here_and_open_elsewhere_is_told_of_no_more() {
        let mut set = PollSet::keeping();
        let (mut a, b) = UnixStream::pair().unwrap();
        let elsewhere = b.try_clone().unwrap();
        assert!(!kept_ready(&mut set, b.as_fd(), false));
        drop(b);
        a.write_all(b"x").unwrap();
        let (_c, d) = UnixStream::pair().unwrap();
        for _ in 0..3 {
            assert!(!kept_ready(&mut set, d.as_fd(), false));
        }
        assert!(set.kept.is_some());
        drop(elsewhere);
    }

    #[test]
    fn a_file_the_kernel_keeps_none_of_is_polled() {
        let mut set = PollSet::keeping();
        let file = std::fs::File::open("/proc/self/exe").unwrap();
        assert!(kept_ready(&mut set, file.as_fd(), false));
        assert!(set.kept.is_none());
    }

    #[test]
    fn a_leftover_whose_number_is_another_file_now_is_not_taken_for_it() {
        let mut set = PollSet::keeping();
        let (mut a, b) = UnixStream::pair().unwrap();
        let elsewhere = b.try_clone().unwrap();
        assert!(!kept_ready(&mut set, b.as_fd(), false));
        let (_c, d) = UnixStream::pair().unwrap();
        renumber(d.as_fd(), b.as_fd());
        // Ready is the file that had the number, not the one that has it.
        a.write_all(b"x").unwrap();
        for _ in 0..3 {
            assert!(!kept_ready(&mut set, b.as_fd(), false));
        }
        assert!(set.kept.is_some());
        drop(elsewhere);
    }

    #[test]
    fn a_kept_set_waits_no_whole_millisecond_for_less() {
        let mut set = PollSet::keeping();
        let (_a, b) = UnixStream::pair().unwrap();
        set.watch(b.as_fd(), false);
        let wanted = Duration::from_micros(100);
        let waits = (0..50).map(|_| {
            let start = std::time::Instant::now();
            assert_eq!(set.wait_kept(Some(wanted), true).unwrap(), 0);
            start.elapsed()
        });
        // A busy machine makes some longer, none shorter.
        let shortest = waits.min().unwrap();
        assert!(shortest >= wanted, "{shortest:?}");
        assert!(shortest < Duration::from_micros(900), "{shortest:?}");
    }

    #[test]
    fn a_kept_set_follows_a_fleeting_number_without_a_word() {
        let mut set = PollSet::keeping();
        let (_a, b) = UnixStream::pair().unwrap();
        let mut ready = |fd: BorrowedFd<'_>| {
            set.clear();
            set.watch_fleeting(fd);
            set.wait_kept(Some(Duration::ZERO), true).unwrap() == 1
        };
        assert!(!ready(b.as_fd()));
        let (mut c, d) = UnixStream::pair().unwrap();
        c.write_all(b"x").unwrap();
        renumber(d.as_fd(), b.as_fd());
        assert!(ready(b.as_fd()));
    }
}
