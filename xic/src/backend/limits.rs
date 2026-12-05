//! How many descriptors we may hold. Every client's buffers, pools and pipes
//! are ours to hold, so xic allows itself more than the usual 1024; the
//! programs it starts are given back what xic was started with.

use std::io;
use std::sync::OnceLock;

/// As many as we ask for, where the hard limit allows: room for several
/// greedy clients at their caps, and still few enough that a program walking
/// all of them is not held up.
const WANTED: libc::rlim_t = 16 * 1024;

/// The limit we were started with, once raised.
static STARTED_WITH: OnceLock<libc::rlimit> = OnceLock::new();

fn limit(pid: u32, new: Option<&libc::rlimit>) -> io::Result<libc::rlimit> {
    let mut old = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let new = new.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: both pointers are null or to a whole `rlimit` of ours, the
    // second written.
    let done = unsafe { libc::prlimit(pid.cast_signed(), libc::RLIMIT_NOFILE, new, &mut old) };
    match done {
        0 => Ok(old),
        _ => Err(io::Error::last_os_error()),
    }
}

/// What the soft limit is to be, of one that is `now`.
fn raised(now: libc::rlimit) -> libc::rlimit {
    libc::rlimit {
        rlim_cur: WANTED.min(now.rlim_max).max(now.rlim_cur),
        ..now
    }
}

/// Raises our own soft limit.
pub fn raise_descriptors() -> io::Result<()> {
    let now = limit(0, None)?;
    // The first call's is what we were started with.
    let _ = STARTED_WITH.set(now);
    limit(0, Some(&raised(now))).map(drop)
}

/// Gives a program we started the limit we were started with. Set from here
/// once it runs: doing it between fork and exec would have us forked for every
/// program, which costs a frame's time. What it starts in the moment before
/// keeps ours, which is harmless at [`WANTED`].
pub fn give_back(pid: u32) -> io::Result<()> {
    match STARTED_WITH.get() {
        Some(started) => limit(pid, Some(started)).map(drop),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(soft: libc::rlim_t, hard: libc::rlim_t) -> libc::rlim_t {
        let now = libc::rlimit {
            rlim_cur: soft,
            rlim_max: hard,
        };
        raised(now).rlim_cur
    }

    #[test]
    fn accepts_raising_the_soft_limit_as_far_as_wanted_or_allowed() {
        assert_eq!(of(1024, 524_288), WANTED);
        assert_eq!(of(1024, 4096), 4096);
    }

    #[test]
    fn rejects_lowering_a_limit_already_above() {
        assert_eq!(of(1_048_576, 1_048_576), 1_048_576);
    }
}
