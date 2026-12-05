//! Starting a program xic trusts: it gets one end of a socket made for it
//! alone, named by `WAYLAND_SOCKET`, which libwayland uses before
//! `WAYLAND_DISPLAY` and then forgets. Nothing else is told of it, so no other
//! program can have its privileges, whatever it claims to be.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use super::child::Child;

/// The socket on a descriptor above standard input, output and error: on one
/// of those, setting up the child's would take its place.
fn above_standard(socket: UnixStream) -> io::Result<OwnedFd> {
    if socket.as_raw_fd() > 2 {
        return Ok(socket.into());
    }
    // SAFETY: duplicates our own open descriptor.
    let moved = unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
    match moved {
        // SAFETY: a descriptor the kernel just gave us.
        0.. => Ok(unsafe { OwnedFd::from_raw_fd(moved) }),
        _ => Err(io::Error::last_os_error()),
    }
}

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
    let theirs = above_standard(theirs)?;
    let [program, arguments @ ..] = argv else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    prepare(&mut command);
    super::forget_host(&mut command);
    let fd = theirs.as_raw_fd();
    command.env("WAYLAND_SOCKET", fd.to_string());
    // Both ends are closed on exec, as everything of ours is made to be; only
    // in this child, after the fork, is its end let through, so that no other
    // program started gets it.
    // SAFETY: between fork and exec only `fcntl` runs, which is safe there.
    unsafe { command.pre_exec(move || keep(fd)) };
    let child = Child::spawn(command)?;
    drop(theirs);
    Ok((child, ours))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// Whatever was put there: a trusted program is no way to the host.
    #[test]
    fn a_trusted_program_hears_nothing_of_the_host_compositor() {
        let name = format!("trusted-env-{}", std::process::id());
        let path = std::env::current_exe().unwrap().with_extension(name);
        let _ = std::fs::remove_file(&path);
        let script = "echo \"[$NIRI_SOCKET$SWAYSOCK$HYPRLAND_INSTANCE_SIGNATURE]\" >\"$0\"";
        let argv = ["sh", "-c", script, path.to_str().unwrap()];
        let (mut child, _socket) = start(&argv, |command| {
            for host in ["NIRI_SOCKET", "SWAYSOCK", "HYPRLAND_INSTANCE_SIGNATURE"] {
                command.env(host, "the host's");
            }
        })
        .unwrap();
        let start = Instant::now();
        while !child.has_ended() {
            assert!(start.elapsed().as_secs() < 2, "never ended");
            std::thread::yield_now();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[]\n");
        std::fs::remove_file(path).unwrap();
    }
}
