//! Who is at the other end of a socket, as the kernel tells.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, BorrowedFd};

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
    fn a_socket_of_our_own_names_us() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(super::process(ours.as_fd()).unwrap(), std::process::id());
        assert_eq!(super::user(ours.as_fd()).unwrap(), super::own_user());
    }
}
