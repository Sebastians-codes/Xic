//! The clock timer: once a second where something needs that, else on each
//! new minute, by the wall clock, so that it is right after a suspend or
//! when the time is set.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Second,
    Minute,
}

pub struct Ticker {
    fd: OwnedFd,
    /// What it is set to; `None` has it set anew.
    every: Option<Tick>,
}

/// The timer setting for `every`, at `now` seconds since the epoch, with its
/// flags. A minute's starts in the past, at the current one: it fires at once,
/// then on each new one.
fn setting(every: Tick, now: i64) -> (i32, libc::itimerspec) {
    // SAFETY: plain numbers, all zero is valid.
    let mut spec: libc::itimerspec = unsafe { std::mem::zeroed() };
    match every {
        Tick::Second => {
            (spec.it_interval.tv_sec, spec.it_value.tv_sec) = (1, 1);
            (0, spec)
        }
        Tick::Minute => {
            (spec.it_interval.tv_sec, spec.it_value.tv_sec) = (60, (now - now.rem_euclid(60)) as _);
            (libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET, spec)
        }
    }
}

impl Ticker {
    pub fn new() -> std::io::Result<Self> {
        // SAFETY: no memory involved.
        let fd = unsafe { libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_CLOEXEC | libc::TFD_NONBLOCK) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: a descriptor the kernel just gave us.
        let mut ticker = Self { fd: unsafe { OwnedFd::from_raw_fd(fd) }, every: None };
        ticker.follow(Tick::Second);
        Ok(ticker)
    }

    pub fn fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }

    /// Fire `every` so often from now on; no change leaves it running.
    pub fn follow(&mut self, every: Tick) {
        if self.every == Some(every) {
            return;
        }
        // SAFETY: only reads the clock.
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        let (flags, spec) = setting(every, now as i64);
        // SAFETY: `spec` lives across the call; no old value is asked for.
        unsafe { libc::timerfd_settime(self.fd(), flags, &spec, std::ptr::null_mut()) };
        self.every = Some(every);
    }

    /// Takes what made it readable.
    pub fn read(&mut self) {
        let mut count = 0u64;
        // SAFETY: eight bytes into a u64.
        let read = unsafe { libc::read(self.fd(), (&mut count as *mut u64).cast(), 8) };
        // The time was set: the next minute is elsewhere now.
        if read < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECANCELED) {
            self.every = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long `poll()` waits for the ticker, at most `ms`.
    fn fires(ticker: &Ticker, ms: i32) -> bool {
        let mut fd = libc::pollfd { fd: ticker.fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one `pollfd`, living across the call.
        unsafe { libc::poll(&mut fd, 1, ms) == 1 }
    }

    #[test]
    fn accepts_a_minute_timer_that_fires_at_once_and_then_waits() {
        let mut ticker = Ticker::new().unwrap();
        ticker.follow(Tick::Minute);
        assert!(fires(&ticker, 1000), "the current minute");
        ticker.read();
        // (Unless a new minute starts just now.)
        // SAFETY: only reads the clock.
        let second = unsafe { libc::time(std::ptr::null_mut()) } % 60;
        assert!(second >= 58 || !fires(&ticker, 1200), "no tick a second");
    }

    #[test]
    fn rejects_a_minute_timer_set_off_the_minute() {
        let (flags, spec) = setting(Tick::Minute, 1_000_000_037);
        assert_eq!((spec.it_value.tv_sec, spec.it_interval.tv_sec), (999_999_960 + 60, 60));
        assert_ne!(flags & libc::TFD_TIMER_ABSTIME, 0);
    }
}
