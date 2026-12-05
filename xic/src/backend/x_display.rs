//! An X display held as an X server holds one: its lock file, naming us, and
//! the sockets clients connect to, listening. Held by xic and handed to
//! whatever serves it, so the number is ours before any program is told of
//! it, stays ours while the server is started again, and a client that
//! connects meanwhile waits for the next one.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::{Path, PathBuf};

/// The displays tried, from `:0` up.
const DISPLAYS: u32 = 33;

#[derive(Debug)]
pub struct XDisplay {
    pub number: u32,
    /// The socket in the file system and the abstract one of the same name.
    pub sockets: [OwnedFd; 2],
    lock: PathBuf,
    socket: PathBuf,
}

/// Whether the lock at `path` names a process that is no more: one left by an
/// X server, or a xic, that was killed.
fn left_behind(path: &Path) -> bool {
    let Ok(said) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(pid @ 1..) = said.trim().parse::<i32>() else {
        return false;
    };
    // SAFETY: signal 0 sends nothing; it only asks whether the process is.
    let there = unsafe { libc::kill(pid, 0) };
    there != 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// Makes the lock file whole, naming us, or not at all: a server that finds
/// half of one takes it for rubbish and removes it.
fn lock(root: &Path, number: u32) -> io::Result<PathBuf> {
    let us = std::process::id();
    let made = root.join(format!(".tX{number}-lock.{us}"));
    // Ours from an earlier try, if there at all.
    let _ = fs::remove_file(&made);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o444)
        .open(&made)?;
    let path = root.join(format!(".X{number}-lock"));
    let linked = writeln!(file, "{us:>10}").and_then(|()| fs::hard_link(&made, &path));
    let _ = fs::remove_file(&made);
    linked.map(|()| path)
}

/// The listening sockets of the display whose socket file is `path`.
fn listen(path: &Path) -> io::Result<[OwnedFd; 2]> {
    let name = SocketAddr::from_abstract_name(path.as_os_str().as_bytes())?;
    let nameless = UnixListener::bind_addr(&name)?;
    Ok([UnixListener::bind(path)?.into(), nameless.into()])
}

/// The directory of the sockets, made as X wants it if nobody has yet.
fn socket_directory(root: &Path) -> io::Result<PathBuf> {
    let directory = root.join(".X11-unix");
    match fs::create_dir(&directory) {
        Ok(()) => fs::set_permissions(&directory, fs::Permissions::from_mode(0o1777))?,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    Ok(directory)
}

impl XDisplay {
    /// Takes the first display nobody holds under `root` (`/tmp`, where X
    /// keeps them).
    pub fn claim(root: &Path) -> io::Result<Self> {
        let directory = socket_directory(root)?;
        (0..DISPLAYS)
            .find_map(|number| Self::take(root, &directory, number))
            .ok_or_else(|| io::Error::other("no X display is free"))
    }

    fn take(root: &Path, directory: &Path, number: u32) -> Option<Self> {
        let old = root.join(format!(".X{number}-lock"));
        let stale = left_behind(&old) && fs::remove_file(&old).is_ok();
        let lock = lock(root, number).ok()?;
        let socket = directory.join(format!("X{number}"));
        if stale {
            // Fails harmlessly where none was left with the lock.
            let _ = fs::remove_file(&socket);
        }
        // A socket without a lock may still be someone's, and is left alone.
        let sockets = match socket.symlink_metadata() {
            Err(_) => listen(&socket).ok(),
            Ok(_) => None,
        };
        let Some(sockets) = sockets else {
            let _ = fs::remove_file(&lock);
            return None;
        };
        Some(XDisplay {
            number,
            sockets,
            lock,
            socket,
        })
    }
}

impl Drop for XDisplay {
    fn drop(&mut self) {
        // Nothing to do about a failure while letting go.
        let _ = fs::remove_file(&self.socket);
        let _ = fs::remove_file(&self.lock);
    }
}

#[cfg(test)]
mod tests;
