//! Who is at the other end of a socket, as the kernel tells.

use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

use crate::backend::poll;

/// More than an environment usually is; what is past it is not looked at.
const MOST_ENVIRONMENT: u64 = 1 << 20;

/// The user we run as.
pub fn own_user() -> u32 {
    // SAFETY: takes nothing and cannot fail.
    unsafe { libc::geteuid() }
}

/// The user of the process that connected (`SO_PEERCRED`).
pub fn user(socket: BorrowedFd<'_>) -> io::Result<u32> {
    Ok(credentials(socket)?.uid)
}

/// The process that connected.
pub fn process(socket: BorrowedFd<'_>) -> io::Result<u32> {
    Ok(credentials(socket)?.pid.cast_unsigned())
}

/// Whether the process at `asker` was started, however indirectly, by the one
/// at `owner`, or is it: both still running, and `owner` not `xic`, whose
/// pairs of sockets name it for every client it handed one.
pub fn descends(asker: BorrowedFd<'_>, owner: BorrowedFd<'_>, xic: u32) -> bool {
    let (Ok(from), Ok(to)) = (process(asker), process(owner)) else {
        return false;
    };
    // Asked after the walk: a number is given away only once its process
    // ended, so what runs now still had it on the way up.
    to > 1 && to != xic && comes_from(from, |p| p == to) && running(asker) && running(owner)
}

/// Whether the process that connected has not ended (`SO_PEERPIDFD`).
fn running(socket: BorrowedFd<'_>) -> bool {
    handle(socket).is_ok_and(|it| poll::ready(it.as_fd()).is_ok_and(|ended| !ended))
}

/// A descriptor of the process that connected, which stays that one's when its
/// number is given to another.
fn handle(socket: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    let mut handle: libc::c_int = -1;
    let mut length = size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: `handle` is writable for `length` bytes during the call, and
    // `length` says so.
    let done = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERPIDFD,
            (&raw mut handle).cast(),
            &raw mut length,
        )
    };
    match done {
        // SAFETY: the kernel made this descriptor for us just now.
        0 if handle >= 0 => Ok(unsafe { OwnedFd::from_raw_fd(handle) }),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Processes looked at on the way up: more is a loop.
const DEEPEST: usize = 32;

/// The process that started `process`, or that took it over since.
pub fn parent(process: u32) -> Option<u32> {
    let stat = fs::read(format!("/proc/{process}/stat")).ok()?;
    parent_in(&String::from_utf8_lossy(&stat)).filter(|&p| p > 1)
}

/// The second word after the name, which may hold anything.
fn parent_in(stat: &str) -> Option<u32> {
    let (_, after) = stat.rsplit_once(')')?;
    after.split_whitespace().nth(1)?.parse().ok()
}

/// Whether `process` or one of those it was started by is `one`.
pub fn comes_from(process: u32, one: impl Fn(u32) -> bool) -> bool {
    let line = std::iter::successors(Some(process), |&p| parent(p));
    line.take(DEEPEST).any(one)
}

/// The number the variable `name` was set to where `process` was started.
/// Nothing else of its environment is kept.
pub fn number_given(process: u32, name: &str) -> Option<u32> {
    let mut all = Vec::new();
    let file = File::open(format!("/proc/{process}/environ")).ok()?;
    file.take(MOST_ENVIRONMENT).read_to_end(&mut all).ok()?;
    number_in(&all, name)
}

fn number_in(environment: &[u8], name: &str) -> Option<u32> {
    let mut variables = environment.split(|&b| b == 0);
    let value = variables.find_map(|v| v.strip_prefix(name.as_bytes())?.strip_prefix(b"="))?;
    std::str::from_utf8(value).ok()?.parse().ok()
}

fn credentials(socket: BorrowedFd<'_>) -> io::Result<libc::ucred> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `peer` is writable for `length` bytes during the call, and
    // `length` says so.
    let done = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &raw mut length,
        )
    };
    match done {
        0 if length as usize == size_of::<libc::ucred>() => Ok(peer),
        0 => Err(io::Error::other("the kernel told only part of the peer")),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    use std::os::unix::net::UnixListener;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    /// The far end of a connection `run` made before it became what it is, so
    /// that the kernel names it as the peer.
    fn connected(mut run: Command, at: &str) -> (UnixStream, Child) {
        let dir = std::env::temp_dir().join(format!("xic-peer-{}-{at}", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        let listener = UnixListener::bind(&dir).unwrap();
        let path = dir.clone();
        // SAFETY: the test's child only connects a socket before it execs.
        unsafe {
            run.pre_exec(move || UnixStream::connect(&path).map(std::mem::forget));
        }
        let child = run.spawn().unwrap();
        let socket = listener.accept().unwrap().0;
        std::fs::remove_file(&dir).unwrap();
        (socket, child)
    }

    fn sleeper(at: &str) -> (UnixStream, Child) {
        let mut run = Command::new("sleep");
        run.arg("5");
        connected(run, at)
    }

    fn descends(asker: &UnixStream, owner: &UnixStream, xic: u32) -> bool {
        super::descends(asker.as_fd(), owner.as_fd(), xic)
    }

    #[test]
    fn accepts_a_process_the_windows_own_started() {
        let (own, _other) = UnixStream::pair().unwrap();
        let (child, mut running) = sleeper("child");
        assert!(descends(&child, &own, 1));
        assert!(descends(&child, &child, 1));
        running.kill().unwrap();
        running.wait().unwrap();
    }

    #[test]
    fn rejects_a_process_the_window_did_not_start_and_xics_own() {
        let (own, _other) = UnixStream::pair().unwrap();
        let (child, mut running) = sleeper("parent");
        assert!(!descends(&own, &child, 1));
        assert!(!descends(&child, &own, std::process::id()));
        running.kill().unwrap();
        running.wait().unwrap();
    }

    #[test]
    fn rejects_once_the_process_that_connected_has_ended() {
        let (gone, mut child) = connected(Command::new("true"), "gone");
        child.wait().unwrap();
        assert!(!descends(&gone, &gone, 1));
    }

    #[test]
    fn accepts_a_number_given_to_a_process_as_it_was_started() {
        let given = |all: &[u8]| super::number_in(all, "MARK");
        assert_eq!(given(b"A=1\0MARK=12\0B=2\0"), Some(12));
        let mut child = std::process::Command::new("cat");
        child.env("MARK", "7");
        child.stdin(std::process::Stdio::piped());
        child.stdout(std::process::Stdio::piped());
        let mut child = child.spawn().unwrap();
        // Only the program itself, no longer on its way to it, says it back.
        child.stdin.as_mut().unwrap().write_all(b"x").unwrap();
        let mut said = [0; 1];
        child
            .stdout
            .as_mut()
            .unwrap()
            .read_exact(&mut said)
            .unwrap();
        let found = super::number_given(child.id(), "MARK");
        // Its input ends with this.
        child.wait().unwrap();
        assert_eq!(found, Some(7));
    }

    #[test]
    fn rejects_other_variables_and_what_is_no_number() {
        for all in [
            "MARKS=1\0",
            "XMARK=1\0",
            "MARK=\0",
            "MARK=-1\0",
            "MARK\0",
            "",
        ] {
            assert_eq!(super::number_in(all.as_bytes(), "MARK"), None, "{all}");
        }
    }

    #[test]
    fn accepts_a_process_and_what_it_started() {
        let own = std::process::id();
        assert!(super::comes_from(own, |p| p == own));
        let mut child = std::process::Command::new("cat");
        let child = child.stdin(std::process::Stdio::piped()).spawn();
        let mut child = child.unwrap();
        assert!(super::comes_from(child.id(), |p| p == own));
        // Its input ends with this.
        child.wait().unwrap();
        assert_eq!(super::parent_in("7 (a) b) S 3 7 7"), Some(3));
    }

    #[test]
    fn rejects_who_started_a_process_and_one_that_is_gone() {
        let own = std::process::id();
        let mut child = std::process::Command::new("cat");
        let child = child.stdin(std::process::Stdio::piped()).spawn();
        let mut child = child.unwrap();
        assert!(!super::comes_from(own, |p| p == child.id()));
        child.wait().unwrap();
        assert!(!super::comes_from(child.id(), |p| p == own));
        assert_eq!(super::parent_in("7 (a"), None);
    }

    #[test]
    fn a_socket_of_our_own_names_us() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(super::process(ours.as_fd()).unwrap(), std::process::id());
        assert_eq!(super::user(ours.as_fd()).unwrap(), super::own_user());
    }
}
