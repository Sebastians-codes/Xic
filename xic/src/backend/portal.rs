//! The socket made for the screen-share portal: it and the programs it starts
//! (a screenshot taker, a chooser) find it as their `WAYLAND_DISPLAY`, and
//! may capture the screen through it. A folder only its owner can enter
//! holds it; who of that user's programs is let in, `event_loop/portal.rs`
//! says.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct PortalSocket {
    socket: UnixListener,
    folder: PathBuf,
    path: PathBuf,
}

impl PortalSocket {
    /// Listens in a folder named `name` in `directory`.
    pub fn bind(directory: &Path, name: &str) -> io::Result<Self> {
        let folder = directory.join(name);
        match DirBuilder::new().mode(0o700).create(&folder) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        // One left by a xic that was killed, or made by someone else.
        if !fs::symlink_metadata(&folder)?.is_dir() {
            return Err(io::Error::other("the portal's folder is no folder"));
        }
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        let path = folder.join("wayland");
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let socket = UnixListener::bind(&path)?;
        socket.set_nonblocking(true)?;
        Ok(PortalSocket {
            socket,
            folder,
            path,
        })
    }

    /// What `WAYLAND_DISPLAY` should say.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The next waiting client, if any.
    pub fn accept(&self) -> io::Result<Option<UnixStream>> {
        loop {
            match self.socket.accept() {
                Ok((stream, _)) => return Ok(Some(stream)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl AsFd for PortalSocket {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

impl Drop for PortalSocket {
    fn drop(&mut self) {
        // Nothing to do about a failure while going away.
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(&self.folder);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn only_its_owner_can_reach_the_socket_and_it_goes_with_xic() {
        let dir = Scratch::beside_the_tests("portal");
        // A folder left open by someone is closed.
        fs::create_dir(dir.join("p")).unwrap();
        fs::set_permissions(dir.join("p"), fs::Permissions::from_mode(0o777)).unwrap();
        let socket = PortalSocket::bind(&dir, "p").unwrap();
        assert_eq!(fs::metadata(dir.join("p")).unwrap().mode() & 0o777, 0o700);
        UnixStream::connect(socket.path()).unwrap();
        assert!(socket.accept().unwrap().is_some());
        drop(socket);
        assert!(!dir.join("p").exists());
    }

    #[test]
    fn rejects_a_folder_that_is_a_link_elsewhere() {
        let dir = Scratch::beside_the_tests("portal-link");
        fs::create_dir(dir.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), dir.join("p")).unwrap();
        assert!(PortalSocket::bind(&dir, "p").is_err());
    }
}
