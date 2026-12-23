//! The side of `xic dump` and `xic set`: finding the xic meant and asking it.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config;
use crate::control::{self, Request};

/// Longer than any answer should take.
const PATIENCE: Duration = Duration::from_secs(5);

/// The environment that says which xic is meant.
#[derive(Debug, Default)]
pub struct Named {
    /// `XIC_SOCKET`.
    pub socket: Option<String>,
    pub wayland_display: Option<String>,
    pub runtime: Option<String>,
}

impl Named {
    pub fn from_environment() -> Self {
        let variable = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        Named {
            socket: variable(config::SOCKET_VARIABLE),
            wayland_display: variable("WAYLAND_DISPLAY"),
            runtime: variable("XDG_RUNTIME_DIR"),
        }
    }

    /// The socket of the xic meant: the one `XIC_SOCKET` names; else that of
    /// the Wayland display we are on, when it is an xic's; else the only one
    /// running, as seen from outside it.
    pub fn find(&self) -> Result<PathBuf, String> {
        if let Some(socket) = &self.socket {
            return Ok(socket.into());
        }
        let runtime = self.runtime.as_deref().map(Path::new);
        let runtime = runtime.ok_or("XDG_RUNTIME_DIR is not set")?;
        if let Some(display) = &self.wayland_display {
            let ours = super::path(runtime, display);
            if ours.exists() {
                return Ok(ours);
            }
        }
        let mut running = running(runtime).map_err(|e| format!("{}: {e}", runtime.display()))?;
        match running.len() {
            0 => Err("no running xic found".to_owned()),
            1 => Ok(running.remove(0)),
            _ => {
                let each: Vec<_> = running.iter().map(|p| p.display().to_string()).collect();
                let variable = config::SOCKET_VARIABLE;
                Err(format!("name one with {variable}: {}", each.join(", ")))
            }
        }
    }
}

/// The control sockets in `runtime` that something answers on.
fn running(runtime: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(runtime)? {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        let ours = name.starts_with("xic-") && name.ends_with(".sock");
        let path = runtime.join(&*name);
        if ours && UnixStream::connect(&path).is_ok() {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// Asks the xic at `socket` and returns what it answered.
pub fn ask(socket: &Path, request: &Request) -> Result<String, String> {
    let line = request.line().ok_or("that cannot be asked in one line")?;
    let exchange = || -> io::Result<Vec<u8>> {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        stream.write_all(line.as_bytes())?;
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply)?;
        Ok(reply)
    };
    let reply = exchange().map_err(|e| format!("cannot ask xic at {}: {e}", socket.display()))?;
    control::answer(&reply)
}

#[cfg(test)]
mod tests {
    use std::net::Shutdown;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::scratch::Scratch;

    fn named(
        runtime: &Path,
        socket: Option<&str>,
        display: Option<&str>,
    ) -> Result<PathBuf, String> {
        Named {
            socket: socket.map(str::to_owned),
            wayland_display: display.map(str::to_owned),
            runtime: runtime.to_str().map(str::to_owned),
        }
        .find()
    }

    #[test]
    fn the_xic_named_comes_before_the_one_we_are_on_and_the_only_one() {
        let dir = Scratch::beside_the_tests("xicr");
        let none = named(&dir, None, Some("wayland-1")).unwrap_err();
        assert!(none.contains("no running xic"), "{none}");
        let first = super::super::path(&dir, "wayland-2");
        let _first = UnixListener::bind(&first).unwrap();
        // A dead one, left behind, is not running. Shut down, not only closed:
        // a program another test starts has a copy of it until its exec.
        let dead = UnixListener::bind(super::super::path(&dir, "wayland-3")).unwrap();
        let dead = UnixStream::from(OwnedFd::from(dead));
        dead.shutdown(Shutdown::Both).unwrap();
        drop(dead);
        assert_eq!(named(&dir, None, Some("wayland-1")), Ok(first.clone()));
        let second = super::super::path(&dir, "wayland-4");
        let _second = UnixListener::bind(&second).unwrap();
        let several = named(&dir, None, None).unwrap_err();
        assert!(several.contains("XIC_SOCKET"), "{several}");
        assert_eq!(named(&dir, None, Some("wayland-4")), Ok(second));
        assert_eq!(named(&dir, Some("/x"), Some("wayland-4")), Ok("/x".into()));
    }
}
