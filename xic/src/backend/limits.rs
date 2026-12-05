//! How many descriptors we may hold. Every client's buffers, pools and pipes
//! are ours to hold, so xic allows itself more than the usual 1024; the
//! programs it starts are given back what xic was started with.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::OnceLock;

/// As many as we ask for, where the hard limit allows: room for several
/// greedy clients at their caps, and still few enough that a program walking
/// all of them is not held up.
const WANTED: libc::rlim_t = 16 * 1024;

/// The limit we were started with, once raised.
static STARTED_WITH: OnceLock<libc::rlimit> = OnceLock::new();

/// Our own limit, set to `new` if there is one; what it was.
fn limit(new: Option<&libc::rlimit>) -> io::Result<libc::rlimit> {
    let mut old = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let new = new.map_or(std::ptr::null(), std::ptr::from_ref);
    // SAFETY: both pointers are null or to a whole `rlimit` of ours, the
    // second written.
    let done = unsafe { libc::prlimit(0, libc::RLIMIT_NOFILE, new, &mut old) };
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
    let now = limit(None)?;
    // The first call's is what we were started with.
    let _ = STARTED_WITH.set(now);
    limit(Some(&raised(now))).map(drop)
}

/// The soft limit we were started with, once raised: for a shell to take back
/// before it runs a program.
pub fn started_with() -> Option<u64> {
    STARTED_WITH.get().map(|limit| limit.rlim_cur)
}

/// Has the program `command` starts given the limit we were started with:
/// set between fork and exec, so that neither it nor anything it starts ever
/// has ours. It has us forked for the program, which takes about a
/// millisecond with the GPU's mappings: for what xic runs and watches itself,
/// started with the session or again after it ended.
pub fn give_back(command: &mut Command) {
    let Some(&started) = STARTED_WITH.get() else {
        return;
    };
    let set = move || {
        // SAFETY: reads a whole `rlimit` of ours.
        match unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &started) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    };
    // SAFETY: between fork and exec, `set` makes one system call and reads
    // `errno`: both are async-signal-safe, and nothing is allocated.
    unsafe { command.pre_exec(set) };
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
