//! The descriptors the loop waits for, kept with the kernel (`epoll`) from
//! one wait to the next. `poll()` gives it all of them each time, which with
//! 40 takes 11 µs a wake against 3.
//!
//! The kernel keeps files, not numbers: a number closed and given to another
//! file is not watched any more, and a file closed here but held open
//! elsewhere (logind holds the input devices) still is. So all are asked
//! about again unless the caller knows that none was closed since; fleeting
//! ones, as a frame's fence, always. And each is given under a serial of its own: one told of under a serial
//! that is no longer ours is such a leftover, and the set starts over.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::ptr;
use std::time::Duration;

/// The most told of at once; what else is ready is told by the next wait.
const MOST: usize = 32;

/// One descriptor as the kernel was given it.
#[derive(Clone, Copy)]
struct Entry {
    fd: RawFd,
    events: libc::c_short,
    serial: u64,
}

pub(super) struct Kept {
    epoll: OwnedFd,
    /// In the order they were last asked for.
    entries: Vec<Entry>,
    /// The entries before, reused.
    before: Vec<Entry>,
    serial: u64,
}

fn epoll() -> io::Result<OwnedFd> {
    // SAFETY: no memory involved.
    let fd = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a descriptor the kernel just gave us.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

impl Kept {
    pub fn new() -> io::Result<Self> {
        Ok(Kept {
            epoll: epoll()?,
            entries: Vec::new(),
            before: Vec::new(),
            serial: 0,
        })
    }

    fn control(&self, operation: libc::c_int, entry: Entry) -> io::Result<()> {
        let mut event = libc::epoll_event {
            events: entry.events as u32,
            u64: entry.serial,
        };
        // SAFETY: `event` lives for the call, which only reads it.
        let done =
            unsafe { libc::epoll_ctl(self.epoll.as_raw_fd(), operation, entry.fd, &mut event) };
        match done {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Makes the kernel's set `wanted`; `same` says none but the `fleeting`,
    /// which are told apart by their place, was closed since the last time.
    fn follow(&mut self, wanted: &[libc::pollfd], fleeting: &[bool], same: bool) -> io::Result<()> {
        std::mem::swap(&mut self.entries, &mut self.before);
        self.entries.clear();
        for old in &self.before {
            if !wanted.iter().any(|w| w.fd == old.fd) {
                // Refused for one that is closed: gone, or a leftover.
                let _ = self.control(libc::EPOLL_CTL_DEL, *old);
            }
        }
        for (new, &fleeting) in wanted.iter().zip(fleeting) {
            let known = self.before.iter().find(|e| e.fd == new.fd);
            let sure = known.is_some_and(|e| same && !fleeting && e.events == new.events);
            let kept = known.map(|old| Entry {
                events: new.events,
                ..*old
            });
            // Refused for a number that is another file's now.
            let kept = kept.filter(|k| {
                sure && !cfg!(debug_assertions) || self.control(libc::EPOLL_CTL_MOD, *k).is_ok()
            });
            debug_assert!(kept.is_some() || !sure, "{} changed unannounced", new.fd);
            let entry = match kept {
                Some(entry) => entry,
                None => self.add(new)?,
            };
            self.entries.push(entry);
        }
        Ok(())
    }

    fn add(&mut self, new: &libc::pollfd) -> io::Result<Entry> {
        self.serial += 1;
        let entry = Entry {
            fd: new.fd,
            events: new.events,
            serial: self.serial,
        };
        match self.control(libc::EPOLL_CTL_ADD, entry) {
            // The leftover of a duplicate closed since, and this another of
            // the same file under the same number: it is ours again.
            Err(e) if e.raw_os_error() == Some(libc::EEXIST) => {
                self.control(libc::EPOLL_CTL_MOD, entry)?;
            }
            added => added?,
        }
        Ok(entry)
    }

    /// As `poll()` on `wanted`, but to the nanosecond: a frame due at a time
    /// must not go out a millisecond after it.
    pub fn wait(
        &mut self,
        wanted: &mut [libc::pollfd],
        fleeting: &[bool],
        same: bool,
        timeout: Option<Duration>,
    ) -> io::Result<usize> {
        self.follow(wanted, fleeting, same)?;
        let mut told = [libc::epoll_event { events: 0, u64: 0 }; MOST];
        let limit = timeout.map(|t| libc::timespec {
            tv_sec: libc::time_t::try_from(t.as_secs()).unwrap_or(libc::time_t::MAX),
            tv_nsec: t.subsec_nanos().into(),
        });
        let limit = limit.as_ref().map_or(ptr::null(), ptr::from_ref);
        // SAFETY: the kernel writes at most `MOST` events into `told` and
        // reads `limit`, null or a timespec that outlives the call; no signal
        // mask is given.
        let count = unsafe {
            libc::epoll_pwait2(
                self.epoll.as_raw_fd(),
                told.as_mut_ptr(),
                MOST as libc::c_int,
                limit,
                ptr::null(),
            )
        };
        let Ok(count) = usize::try_from(count) else {
            return Err(io::Error::last_os_error());
        };
        let mut ready = 0;
        let mut leftover = false;
        for event in &told[..count] {
            let (events, serial) = (event.events, event.u64);
            match self.entries.iter().position(|e| e.serial == serial) {
                Some(at) => {
                    wanted[at].revents = events as libc::c_short;
                    ready += 1;
                }
                None => leftover = true,
            }
        }
        if leftover {
            // It would wake us for ever, and cannot be taken out: its number
            // is gone.
            self.epoll = epoll()?;
            self.entries.clear();
        }
        Ok(ready)
    }
}
