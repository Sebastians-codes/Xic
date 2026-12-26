//! What the loop acts on: every change there is comes in as one of these.

use std::os::fd::OwnedFd;
use std::time::Duration;

use wire::conn::Conn;

use crate::backend::Event;
use crate::desktop::Plug;
use crate::modes::Mode;
use crate::server::{Board, ClientId, HostDrag, Trust};

/// Everything that can happen to the server.
#[derive(Debug)]
pub enum Input {
    Connected(Box<Conn>, Trust),
    Readable(ClientId),
    Writable(ClientId),
    /// The clock moved to this time.
    Clock(Duration),
    /// The time something was waiting for has come.
    Due,
    /// The nested backend's host has something for us.
    Host,
    /// A backend reports input, or of its own monitor.
    Backend(Event),
    /// The same of a monitor it plugged in.
    Monitor(u32, Event),
    /// A backend has a monitor besides its own, or changed one.
    Plug(Box<Plug>),
    /// It is gone.
    Unplug(u32),
    /// What the display of a monitor offers, there or about to be.
    Modes(u32, Vec<Mode>),
    /// The screen is covered from now on, until a locker takes it over and
    /// unlocks.
    Cover,
    /// The window rules of the config are looked up from now on.
    Rules,
    /// A frame was shown.
    Frame,
    /// The backend has a keymap, of this size, for our clients.
    Keymap(OwnedFd, u32),
    /// A buffer that a `wl_surface`'s first held commit waited for is ready.
    Ready(ClientId, u32),
    /// A client's surface came into sight or left it.
    Shown {
        client: ClientId,
        surface: u32,
        shown: bool,
    },
    /// The host's selection is now something of these types, or nothing.
    HostSelection(Board, Option<Vec<String>>),
    /// The host wants what our clients copied, written into the descriptor.
    HostWants(Board, String, OwnedFd),
    /// What the host said of a drag across our window.
    HostDrag(HostDrag),
    /// `xic set` changed a setting.
    Set {
        key: String,
        value: String,
    },
    /// Whether what draws the monitor can blur: only then are clients offered
    /// it.
    RendererBlurs(bool),
    /// Randomness for an activation token.
    Entropy([u8; 16]),
    /// A replayed client sent this.
    Bytes(ClientId, Vec<u8>, Vec<OwnedFd>),
    /// A replayed client's connection ended.
    Gone(ClientId),
    /// The client stands for many programs: X11's satellite.
    Proxy(ClientId),
    /// These windows, as text, are about to come back after a restart.
    Reopen(String),
    /// The client came by this start of those.
    Started(ClientId, u32),
}
