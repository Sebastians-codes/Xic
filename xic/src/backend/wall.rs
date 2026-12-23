//! The time of day where we are, and a timer that goes by it: it fires at a
//! time of the clock on the wall, and at once when that clock is set or the
//! machine slept.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::{SystemTime, UNIX_EPOCH};

/// Why the timer is ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Woken {
    /// It is the time.
    Due,
    /// The clock was set, or the machine slept: the time is elsewhere now.
    Jumped,
    /// It is not, after all.
    No,
}

#[derive(Debug)]
pub struct Wall(File);

/// Seconds since the epoch.
pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |s| i64::try_from(s.as_secs()).unwrap_or(i64::MAX))
}

fn local(at: i64) -> libc::tm {
    // SAFETY: plain numbers and a pointer that may be null.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both are ours, and live across the call.
    unsafe { libc::localtime_r(&at, &mut tm) };
    tm
}

/// When the local time `tm` says is; fields out of range carry over.
fn epoch(tm: &mut libc::tm) -> i64 {
    // Whether summer time holds then is not known.
    tm.tm_isdst = -1;
    // SAFETY: `tm` is ours. It also reads the time zone again, should that
    // have changed.
    unsafe { libc::mktime(tm) }
}

/// The minute of the local day it is at `at`.
pub fn minute(at: i64) -> u16 {
    // Has the zone read again.
    epoch(&mut local(at));
    let tm = local(at);
    u16::try_from(tm.tm_hour * 60 + tm.tm_min).unwrap_or(0)
}

/// When it is `minute` of the local day next, after `at`.
pub fn next(at: i64, minute: u16) -> i64 {
    let on = |days: i32| {
        let mut tm = local(at);
        tm.tm_mday += days;
        (tm.tm_hour, tm.tm_min) = (i32::from(minute / 60), i32::from(minute % 60));
        tm.tm_sec = 0;
        epoch(&mut tm)
    };
    let today = on(0);
    if today > at { today } else { on(1) }
}

impl Wall {
    pub fn new() -> io::Result<Self> {
        let flags = libc::TFD_CLOEXEC | libc::TFD_NONBLOCK;
        // SAFETY: no pointers.
        let fd = unsafe { libc::timerfd_create(libc::CLOCK_REALTIME, flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a descriptor the kernel just gave us, nobody else's.
        Ok(Wall(File::from(unsafe { OwnedFd::from_raw_fd(fd) })))
    }

    /// Fires at `at`, once, or when the clock jumps before.
    pub fn arm(&self, at: i64) -> io::Result<()> {
        // SAFETY: plain numbers.
        let mut spec: libc::itimerspec = unsafe { std::mem::zeroed() };
        // Zero would disarm it.
        spec.it_value.tv_sec = at.max(1);
        let flags = libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET;
        let fd = self.0.as_raw_fd();
        // SAFETY: `spec` lives across the call; no old value is asked for.
        match unsafe { libc::timerfd_settime(fd, flags, &spec, std::ptr::null_mut()) } {
            0 => Ok(()),
            _ => match io::Error::last_os_error() {
                // It jumped since the last time; armed all the same.
                e if e.raw_os_error() == Some(libc::ECANCELED) => Ok(()),
                e => Err(e),
            },
        }
    }

    /// Takes what made it ready.
    pub fn read(&self) -> io::Result<Woken> {
        match (&self.0).read(&mut [0; 8]) {
            Ok(_) => Ok(Woken::Due),
            Err(e) if e.raw_os_error() == Some(libc::ECANCELED) => Ok(Woken::Jumped),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Woken::No),
            Err(e) => Err(e),
        }
    }
}

impl AsFd for Wall {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::poll;

    #[test]
    fn the_next_time_of_day_is_within_a_day_and_is_that_time() {
        let at = now();
        for wanted in [0, 7 * 60, 21 * 60 + 30, 24 * 60 - 1, minute(at)] {
            let next = next(at, wanted);
            assert!(next > at && next <= at + 25 * 3600, "{wanted}: {next}");
            assert_eq!(next % 60, 0);
            // But for a time a change to summer time leaves out.
            let there = minute(next);
            assert!(there == wanted || there.abs_diff(wanted) == 60, "{there}");
        }
    }

    #[test]
    fn accepts_a_time_that_has_come_and_rejects_one_far_off() {
        let wall = Wall::new().unwrap();
        wall.arm(now() + 1_000_000).unwrap();
        assert!(!poll::ready(wall.as_fd()).unwrap());
        assert_eq!(wall.read().unwrap(), Woken::No);
        wall.arm(now() - 5).unwrap();
        assert!(poll::ready(wall.as_fd()).unwrap());
        assert_eq!(wall.read().unwrap(), Woken::Due);
        assert_eq!(wall.read().unwrap(), Woken::No, "once");
    }
}
