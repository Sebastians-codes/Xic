//! The nested backend: xic as a window of the host compositor. A plain
//! Wayland client on `wire`: it connects, reacts to what the host sends and
//! shows scenes, drawn by Vulkan into dmabufs or by the CPU into shared
//! memory. It never blocks on the host.

mod buffers;
pub mod capturer;
mod clipboard;
mod cursor;
pub mod dmabuf;
mod drag;
mod events;
mod gpu;
mod held;
mod holds;
mod objects;
pub mod pace;
pub mod probe;
pub mod responder;
mod setup;
mod swap;
mod timing;
mod wheel;

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use wire::codec::{Error, Out};
use wire::conn::{Conn, Fill, ReadError};

use super::Event;
use super::clock::Clock;
use super::drm_node::DrmNode;
use crate::surface::dmabuf::Offered;
use buffers::Buffers;
pub use buffers::Presented;
use clipboard::Clipboards;
pub use clipboard::FromHost;
use cursor::Cursors;
pub use cursor::HostCursor;
use drag::Drags;
pub use gpu::kept_folder;
use objects::Objects;
use setup::Setup;

/// Unsent bytes to the host before we give it up.
const CAP: usize = 256 * 1024;

pub struct Nested {
    conn: Conn,
    objects: Objects,
    setup: Setup,
    buffers: Buffers,
    painter: gpu::Painter,
    /// What clients may share as dmabufs, until taken.
    offer: Option<(DrmNode, Vec<Offered>)>,
    /// Whether the renderer draws blur, when that changed, until taken.
    blurs: Option<bool>,
    /// How many buffers have been made: their releases are told apart by it.
    serials: u32,
    /// A frame callback is outstanding: wait for it before the next frame.
    waiting: bool,
    /// The number of a picture made that the host will be asked about, until
    /// taken.
    composed: Option<u32>,
    /// How many such pictures there have been.
    pictures: u32,
    held: held::Held,
    clipboards: Clipboards,
    cursors: Cursors,
    holds: holds::Holds,
    drags: Drags,
    /// The serial of the host's latest input, to take its selections with.
    input_serial: u32,
    /// The host's keymap and its size, until taken.
    keymap: Option<(OwnedFd, u32)>,
    wheel: wheel::Wheel,
    pub clock: Clock,
}

/// The socket of the compositor we run in.
pub fn host_socket(display: Option<&str>, runtime: Option<&str>) -> io::Result<PathBuf> {
    let display = display
        .filter(|d| !d.is_empty())
        .ok_or_else(|| io::Error::other("WAYLAND_DISPLAY is not set: no host compositor"))?;
    let path = PathBuf::from(display);
    if path.is_absolute() {
        return Ok(path);
    }
    match runtime.filter(|r| !r.is_empty()) {
        Some(runtime) => Ok(PathBuf::from(runtime).join(path)),
        None => Err(io::Error::other("XDG_RUNTIME_DIR is not set")),
    }
}

pub(super) fn broken(what: &str) -> io::Error {
    io::Error::other(format!("host connection: {what}"))
}

impl Nested {
    /// Starts talking to the host over `socket`. The window appears as the
    /// answers come in.
    pub fn new(socket: UnixStream, clock: Clock) -> io::Result<Self> {
        let mut nested = Nested {
            conn: Conn::new(socket, CAP)?,
            objects: Objects::default(),
            setup: Setup::default(),
            buffers: Buffers::default(),
            painter: gpu::Painter::default(),
            offer: None,
            blurs: None,
            serials: 0,
            waiting: false,
            composed: None,
            pictures: 0,
            held: held::Held::default(),
            keymap: None,
            wheel: Default::default(),
            clipboards: Clipboards::default(),
            cursors: Cursors::default(),
            holds: holds::Holds::default(),
            drags: Drags::default(),
            input_serial: 0,
            clock,
        };
        nested.start()?;
        Ok(nested)
    }

    fn next_serial(&mut self) -> u32 {
        self.serials += 1;
        self.serials
    }

    fn send(&mut self, write: impl FnOnce(&mut Out) -> Result<(), Error>) -> io::Result<()> {
        self.conn.send(write).map_err(|e| broken(&format!("{e:?}")))
    }

    /// Reads once from the host and appends what happened to `events`.
    pub fn read(&mut self, events: &mut Vec<Event>) -> io::Result<()> {
        let fill = self.conn.fill().map_err(read_error)?;
        while self.dispatch(events)? {}
        if fill == Fill::Closed {
            events.push(Event::Closed);
        }
        Ok(())
    }

    pub fn take_keymap(&mut self) -> Option<(OwnedFd, u32)> {
        self.keymap.take()
    }

    /// Writes what is queued. A host that is gone is noticed when reading.
    pub fn flush(&mut self) -> io::Result<()> {
        match self.conn.flush() {
            Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e),
            _ => Ok(()),
        }
    }

    pub fn pending(&self) -> bool {
        self.conn.pending() > 0
    }
}

fn read_error(error: ReadError) -> io::Error {
    broken(&format!("{error:?}"))
}

impl AsFd for Nested {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.conn.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(display: Option<&str>, runtime: Option<&str>) -> Option<String> {
        let found = host_socket(display, runtime).ok()?;
        Some(found.display().to_string())
    }

    #[test]
    fn accepts_a_name_in_the_runtime_dir_and_an_absolute_path() {
        let named = path(Some("wayland-1"), Some("/run/user/7"));
        assert_eq!(named.as_deref(), Some("/run/user/7/wayland-1"));
        let absolute = path(Some("/tmp/w"), None);
        assert_eq!(absolute.as_deref(), Some("/tmp/w"));
    }

    #[test]
    fn rejects_a_missing_display_or_runtime_dir() {
        assert_eq!(path(None, Some("/run")), None);
        assert_eq!(path(Some(""), Some("/run")), None);
        assert_eq!(path(Some("wayland-1"), None), None);
        assert_eq!(path(Some("wayland-1"), Some("")), None);
    }
}
