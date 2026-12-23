//! The socket clients connect to: `wayland-N` in the runtime directory, held
//! by a lock file beside it as libwayland does; and with it the control
//! socket of this xic.

use std::fs::{self, File, TryLockError};
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::control::{self, ControlSocket};
use super::portal::PortalSocket;
use crate::config;

/// The names tried, `wayland-0` upwards.
const NAMES: u32 = 32;

#[derive(Debug)]
pub struct Listener {
    socket: UnixListener,
    name: String,
    path: PathBuf,
    lock_path: PathBuf,
    control: ControlSocket,
    /// xic runs in a window of another compositor.
    pub nested: bool,
    /// Locked as long as the socket is ours.
    _lock: File,
}

/// Takes the lock file; `None` if another process holds it.
fn lock(path: &Path) -> io::Result<Option<File>> {
    let mut options = File::options();
    let options = options.read(true).write(true).create(true).truncate(false);
    let file = options.open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

impl Listener {
    /// Listens on the first name nobody holds.
    pub fn bind(directory: &Path) -> io::Result<Self> {
        for number in 0..NAMES {
            let name = format!("wayland-{number}");
            let path = directory.join(&name);
            let lock_path = directory.join(format!("{name}.lock"));
            let Some(held) = lock(&lock_path)? else {
                continue;
            };
            // With the lock ours, a socket here is a dead server's.
            match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let socket = UnixListener::bind(&path)?;
            socket.set_nonblocking(true)?;
            let control = ControlSocket::bind(control::path(directory, &name))?;
            return Ok(Listener {
                socket,
                name,
                path,
                lock_path,
                control,
                nested: false,
                _lock: held,
            });
        }
        Err(io::Error::other("every wayland socket name is taken"))
    }

    /// What `WAYLAND_DISPLAY` should say.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn control(&self) -> &ControlSocket {
        &self.control
    }

    /// The portal's own socket, in a folder beside ours.
    pub fn portal_socket(&self) -> io::Result<PortalSocket> {
        let directory = self.path.parent().unwrap_or(Path::new("."));
        PortalSocket::bind(directory, &format!("xic-{}-portal", self.name))
    }

    /// Tells a program we start where we are.
    pub fn child_environment(&self, command: &mut Command) {
        super::forget_host(command);
        // One handed to us is ours alone; a client would use it first.
        command.env_remove("WAYLAND_SOCKET");
        // Only this xic is the session that announces itself.
        command.env_remove(config::ON_READY_VARIABLE);
        // What this xic's own login was started with is not theirs.
        command.env_remove(config::LOCK_VARIABLE);
        // Nor the note of our windows, for another xic to write over.
        command.env_remove(config::REOPEN_VARIABLE);
        // One start's alone.
        command.env_remove(config::REOPENED_VARIABLE);
        for variable in config::SESSION_VARIABLES {
            command.env_remove(variable);
        }
        command.env("WAYLAND_DISPLAY", &self.name);
        command.env(config::SOCKET_VARIABLE, self.control.path());
        match self.nested {
            true => command.env(config::NESTED_VARIABLE, "1"),
            // What xic itself was started in says nothing of its children.
            false => command.env_remove(config::NESTED_VARIABLE),
        };
    }

    /// The next waiting client, if any.
    pub fn accept(&self) -> io::Result<Option<UnixStream>> {
        loop {
            match self.socket.accept() {
                Ok((stream, _)) => return Ok(Some(stream)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                // That one gave up while waiting; the next may not have.
                Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl AsFd for Listener {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Nothing to do about a failure while going away.
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(&self.lock_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn the_file_of_our_windows_is_named_to_nobody() {
        let dir = Scratch::beside_the_tests("reopen-env");
        let listener = Listener::bind(&dir).unwrap();
        let mut command = Command::new("true");
        command.env(config::REOPEN_VARIABLE, "ours");
        listener.child_environment(&mut command);
        let mut all = command.get_envs();
        assert!(all.any(|(name, value)| *name == *config::REOPEN_VARIABLE && value.is_none()));
    }

    #[test]
    fn what_a_nested_xic_starts_is_told_so_and_nothing_else_is() {
        let dir = Scratch::beside_the_tests("nested-env");
        let mut listener = Listener::bind(&dir).unwrap();
        for nested in [true, false] {
            listener.nested = nested;
            let mut command = Command::new("true");
            command.env(config::NESTED_VARIABLE, "from our own start");
            listener.child_environment(&mut command);
            let said = command
                .get_envs()
                .find(|(name, _)| *name == config::NESTED_VARIABLE)
                .and_then(|(_, value)| value);
            assert_eq!(said.is_some_and(|v| v == "1"), nested);
            assert_eq!(said.is_some(), nested);
        }
    }
}
