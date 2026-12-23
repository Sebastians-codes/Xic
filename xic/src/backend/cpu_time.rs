//! The system's clocks: the CPU time this thread has used, which is what a
//! frame costs us whatever else the machine does, and the monotonic clock.

use std::cell::RefCell;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::time::Duration;

pub fn thread() -> Duration {
    read(libc::CLOCK_THREAD_CPUTIME_ID)
}

/// `CLOCK_MONOTONIC`.
pub fn monotonic() -> Duration {
    read(libc::CLOCK_MONOTONIC)
}

/// A time as a clock on the wall and a calendar tell it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
}

/// Now, where the user is.
pub fn local() -> Date {
    // SAFETY: plain numbers and a pointer, for which zero is a value.
    let mut told: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both are ours for the call; `told` stays zero if it fails.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&raw const now, &raw mut told);
    }
    Date {
        year: told.tm_year + 1900,
        month: told.tm_mon + 1,
        day: told.tm_mday,
        hour: told.tm_hour,
        minute: told.tm_min,
        second: told.tm_sec,
    }
}

/// Notes in the frame trace (`server/frame_trace.rs`) that picture `picture`
/// of `monitor` went to the display or the host just now, its GPU work done
/// or handed along with it.
pub fn trace_sent(picture: u32, monitor: u32) {
    if crate::log::frame_trace() {
        let at = monotonic().as_micros();
        crate::log::frame(format_args!("sent {at} {picture} {monitor}"));
    }
}

/// This thread's time on a CPU and time waiting, runnable, for one, from
/// `/proc/thread-self/schedstat`; `None` where that cannot be read. The file
/// stays open for the next call.
pub fn scheduled() -> Option<(Duration, Duration)> {
    thread_local! {
        static STAT: RefCell<Option<File>> = const { RefCell::new(None) };
    }
    STAT.with_borrow_mut(|stat| {
        if stat.is_none() {
            *stat = File::open("/proc/thread-self/schedstat").ok();
        }
        let mut text = [0_u8; 96];
        let read = stat.as_ref()?.read_at(&mut text, 0).ok()?;
        let text = std::str::from_utf8(&text[..read]).ok()?;
        let mut numbers = text.split_whitespace().map(|n| n.parse::<u64>().ok());
        let (running, waiting) = (numbers.next()??, numbers.next()??);
        Some((Duration::from_nanos(running), Duration::from_nanos(waiting)))
    })
}

fn read(clock: libc::clockid_t) -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is writable for the duration of the call.
    let result = unsafe { libc::clock_gettime(clock, &raw mut time) };
    // This clock exists on every Linux; zero would only blank a number.
    if result != 0 {
        return Duration::ZERO;
    }
    let seconds = u64::try_from(time.tv_sec).unwrap_or(0);
    let nanos = u32::try_from(time.tv_nsec).unwrap_or(0);
    Duration::new(seconds, nanos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_thread_has_run_and_reads_so_again() {
        // A thread just begun may have nothing counted to it yet: it works
        // until the kernel has.
        let begun = monotonic();
        let mut running = Duration::ZERO;
        while running.is_zero() && monotonic().saturating_sub(begun) < Duration::from_secs(1) {
            running = scheduled().unwrap().0;
        }
        assert!(running > Duration::ZERO);
        let (again, _) = scheduled().unwrap();
        assert!(again >= running);
    }

    #[test]
    fn work_costs_time_and_it_never_runs_backwards() {
        let before = thread();
        let mut sum = 0_u64;
        // Until the clock moves: it counts our own work only.
        while thread() == before {
            sum = (0..1000).fold(sum, |s, i| std::hint::black_box(s.wrapping_add(i)));
        }
        assert!(thread() > before, "{sum}");
    }
}
