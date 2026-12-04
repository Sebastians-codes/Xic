//! Starting a program xic trusts: it gets one end of a socket made for it
//! alone, named by `WAYLAND_SOCKET`. Nothing else is told of it, so no other
//! program can have its privileges, whatever it claims to be.

use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use super::child::Child;

/// Lets `fd` through an `exec`.
fn keep(fd: RawFd) -> io::Result<()> {
    // SAFETY: changes one flag of a descriptor number; no memory involved.
    match unsafe { libc::fcntl(fd, libc::F_SETFD, 0) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Runs `argv` with what `prepare` adds to its environment, and returns our
/// end of its socket.
pub fn start(argv: &[&str], prepare: impl FnOnce(&mut Command)) -> io::Result<(Child, UnixStream)> {
    let (ours, theirs) = UnixStream::pair()?;
    let [program, arguments @ ..] = argv else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    prepare(&mut command);
    let fd = theirs.as_raw_fd();
    command
        .env("WAYLAND_SOCKET", fd.to_string())
        .env_remove("WAYLAND_DISPLAY");
    // Both ends are closed on exec; only in this child, after the fork, is
    // its end let through, so that no other program started gets it.
    // SAFETY: between fork and exec only `fcntl` runs, which is safe there.
    unsafe { command.pre_exec(move || keep(fd)) };
    let child = Child::spawn(command)?;
    drop(theirs);
    Ok((child, ours))
}
