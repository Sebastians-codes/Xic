//! Who is at the other end of a socket, as the kernel tells.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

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
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;

    #[test]
    fn a_socket_of_our_own_names_us() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        assert_eq!(super::process(ours.as_fd()).unwrap(), std::process::id());
        assert_eq!(super::user(ours.as_fd()).unwrap(), super::own_user());
    }
}
