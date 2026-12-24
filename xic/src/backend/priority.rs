//! A raised priority for the loop, so that a busy machine does not delay the
//! frames and the input it wakes for: a low nice value, which gives it the
//! processor soon after it wakes and still leaves every other thread its
//! share. Not realtime: scheduled so, xic hung at exit inside NVIDIA's driver
//! (xidian). The kernel is told to give it to nothing we fork or start, and
//! to no thread; the one thread the loop waits on asks for it itself. Without
//! `CAP_SYS_NICE` or an `RLIMIT_NICE` that allows it, all stay as they are.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::config;

/// The loop has it.
static LOOP_HAS: AtomicBool = AtomicBool::new(false);

/// Whether to ask, `setting` being what the environment says.
pub fn wanted(setting: Option<&str>) -> bool {
    config::RAISED_PRIORITY && setting != Some("off")
}

/// The calling thread's nice value.
fn nice() -> io::Result<i32> {
    // SAFETY: no addresses; 0 is the calling thread. A value of -1 is told
    // from a failure by `errno`, cleared first.
    unsafe {
        *libc::__errno_location() = 0;
        let nice = libc::getpriority(libc::PRIO_PROCESS, 0);
        match (nice, *libc::__errno_location()) {
            (-1, error) if error != 0 => Err(io::Error::from_raw_os_error(error)),
            _ => Ok(nice),
        }
    }
}

/// Puts the calling thread ahead of normal ones from now on, whatever it is:
/// for one of another program of ours, which has no loop.
pub fn raise() -> io::Result<()> {
    // First, so that nothing is ever started from a thread put ahead without
    // it.
    let normal = libc::sched_param { sched_priority: 0 };
    let policy = libc::SCHED_OTHER | libc::SCHED_RESET_ON_FORK;
    // SAFETY: a whole `sched_param` of ours, only read; 0 is the calling
    // thread.
    if unsafe { libc::sched_setscheduler(0, policy, &normal) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // One started further ahead stays there.
    if nice()? <= config::NICE {
        return Ok(());
    }
    // SAFETY: no addresses; 0 is the calling thread.
    match unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, config::NICE) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Puts the calling thread, the loop's, ahead.
pub fn ahead() -> io::Result<()> {
    raise()?;
    LOOP_HAS.store(true, Ordering::Relaxed);
    Ok(())
}

/// For a thread the loop waits on, before each of its waits: it is put ahead
/// once the loop is. `done` is the thread's own note of that.
pub fn follow(done: &mut bool) {
    if !*done && LOOP_HAS.load(Ordering::Relaxed) {
        // Allowed to the loop, so to us; if not, we are only slower.
        let _ = raise();
        *done = true;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::{Command, Stdio};

    use super::*;
    use crate::backend::child::Child;
    use crate::scratch::Scratch;

    /// The nice value and the policy `/proc/.../stat` says its reader has.
    fn said(stat: &str) -> (i32, i32) {
        // The 19th and 41st fields; the name in the second may hold anything.
        let (_, after) = stat.rsplit_once(')').expect("a stat line");
        let field = |n: usize| after.split_whitespace().nth(n - 3).expect("a field");
        (field(19).parse().unwrap(), field(41).parse().unwrap())
    }

    fn own() -> (i32, i32) {
        said(&fs::read_to_string("/proc/thread-self/stat").unwrap())
    }

    #[test]
    fn accepts_being_asked_unless_switched_off() {
        assert!(wanted(None) && wanted(Some("")) && wanted(Some("on")));
    }

    #[test]
    fn rejects_asking_when_switched_off() {
        assert!(!wanted(Some("off")));
    }

    /// Where the machine does not allow it, the thread stays as it was.
    #[test]
    fn a_thread_put_ahead_hands_that_to_no_program_or_thread_it_starts() {
        // A thread of its own: the others stay as they are.
        let run = std::thread::spawn(|| {
            let before = own();
            if let Err(error) = raise() {
                let refused = [Some(libc::EACCES), Some(libc::EPERM)];
                assert!(refused.contains(&error.raw_os_error()), "{error}");
                assert_eq!(own(), before, "neither nice nor policy");
                return;
            }
            assert!(own().0 <= config::NICE, "{:?}", own());
            let dir = Scratch::beside_the_tests("priority");
            let path = dir.join("stat");
            let mut command = Command::new("cat");
            command.arg("/proc/self/stat").stdin(Stdio::null());
            command.stdout(fs::File::create(&path).unwrap());
            assert!(Child::spawn(command).unwrap().reap().unwrap().success());
            let normal = (0, libc::SCHED_OTHER);
            assert_eq!(said(&fs::read_to_string(path).unwrap()), normal);
            // A thread made from it is a normal one too.
            assert_eq!(std::thread::spawn(own).join().unwrap(), normal);
        });
        run.join().unwrap();
    }
}
