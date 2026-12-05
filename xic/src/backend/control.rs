//! The control socket of one xic: beside its Wayland socket, for the owner
//! alone, and what `xic dump` and `xic set` connect to. And their side of it.

pub mod client;
#[allow(unsafe_code)]
pub(crate) mod peer;

use std::fs;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use crate::log::Level;

/// The socket of the xic whose Wayland socket is `display`.
pub fn path(directory: &Path, display: &str) -> PathBuf {
    directory.join(format!("xic-{display}.sock"))
}

/// Whether a peer of user `peer` may speak on the socket of user `owner`.
fn allowed(peer: u32, owner: u32) -> bool {
    peer == owner
}

#[derive(Debug)]
pub struct ControlSocket {
    socket: UnixListener,
    path: PathBuf,
    owner: u32,
}

impl ControlSocket {
    /// Listens at `path`. The caller holds the lock of the Wayland socket this
    /// one belongs to, so anything already there is a dead xic's.
    pub fn bind(path: PathBuf) -> io::Result<Self> {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let socket = UnixListener::bind(&path)?;
        let owner = peer::own_user();
        let socket = ControlSocket {
            socket,
            path,
            owner,
        };
        fs::set_permissions(&socket.path, fs::Permissions::from_mode(0o600))?;
        socket.socket.set_nonblocking(true)?;
        Ok(socket)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The next waiting connection of the owner, if any, not blocking. Others
    /// are closed unheard.
    pub fn accept(&self) -> io::Result<Option<UnixStream>> {
        loop {
            let stream = match self.socket.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => continue,
                Err(e) => return Err(e),
            };
            match peer::user(stream.as_fd()) {
                Ok(user) if allowed(user, self.owner) => {
                    stream.set_nonblocking(true)?;
                    return Ok(Some(stream));
                }
                Ok(user) => crate::log!(Level::Warn, "control socket: user {user} refused"),
                Err(error) => crate::log!(Level::Warn, "control socket: unknown peer: {error}"),
            }
        }
    }
}

impl AsFd for ControlSocket {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

impl Drop for ControlSocket {
    fn drop(&mut self) {
        // Nothing to do about a failure while going away.
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests;
