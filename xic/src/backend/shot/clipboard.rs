//! The picture on the clipboard: a client of xic's that offers it without a
//! window, over `ext-data-control-v1`, and writes it to whoever pastes.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::Ids;
use wire::proto::{
    Iface, ext_data_control_device_v1 as device, ext_data_control_manager_v1 as manager,
    ext_data_control_source_v1 as source, wl_callback, wl_display, wl_registry,
};

use crate::backend::cpu_time::monotonic;
use crate::backend::poll::{PollSet, never_wait};

const KIND: &str = "image/png";
/// How long xic may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long pastes may go on once something else is copied.
const LAST_PASTES: Duration = Duration::from_secs(10);
/// How many pastes at once; of more, the oldest is given up.
const PASTES: usize = 64;

fn broken(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("the clipboard: {what}"))
}

fn malformed(error: Error) -> io::Error {
    broken(format!("malformed event: {error:?}"))
}

/// Someone pasting.
struct Paste {
    into: File,
    written: usize,
}

impl Paste {
    /// Writes what there is room for; whether there is more to write.
    fn go_on(&mut self, picture: &[u8]) -> bool {
        while let Some(left) = picture.get(self.written..).filter(|l| !l.is_empty()) {
            match self.into.write(left) {
                Ok(0) => return false,
                Ok(some) => self.written += some,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return true,
                // Who pasted has had enough.
                Err(_) => return false,
            }
        }
        false
    }
}

pub struct Clipboard {
    conn: Conn,
    ids: Ids,
    registry: u32,
    synced: u32,
    /// Whether xic answered the last sync.
    answered: bool,
    /// Names of the seat and of the clipboard's global.
    seat: Option<u32>,
    manager: Option<u32>,
    source: u32,
    pastes: Vec<Paste>,
    /// Something else was copied.
    replaced: bool,
}

impl Clipboard {
    /// Offers a picture to be shown by `serve`, instead of what was copied
    /// before.
    pub fn offer(socket: UnixStream) -> io::Result<Self> {
        let mut clipboard = Clipboard {
            conn: Conn::new(socket, 1 << 12)?,
            ids: Ids::client(),
            registry: 0,
            synced: 0,
            answered: false,
            seat: None,
            manager: None,
            source: 0,
            pastes: Vec::new(),
            replaced: false,
        };
        let registry = clipboard.id()?;
        clipboard.registry = registry;
        clipboard.say(|out| wl_display::req::get_registry(out, 1, registry))?;
        clipboard.round_trip()?;
        let (Some(seat), Some(manager)) = (clipboard.seat, clipboard.manager) else {
            return Err(broken("xic offers none"));
        };
        let seat = clipboard.bind(Iface::WlSeat, seat)?;
        let manager = clipboard.bind(Iface::ExtDataControlManagerV1, manager)?;
        let (source, device) = (clipboard.id()?, clipboard.id()?);
        clipboard.source = source;
        clipboard.say(|out| {
            manager::req::create_data_source(out, manager, source)?;
            source::req::offer(out, source, KIND)?;
            manager::req::get_data_device(out, manager, device, seat)?;
            device::req::set_selection(out, device, Some(source))
        })?;
        clipboard.round_trip()?;
        Ok(clipboard)
    }

    fn id(&mut self) -> io::Result<u32> {
        self.ids.allocate().ok_or_else(|| broken("out of ids"))
    }

    fn say(&mut self, write: impl FnOnce(&mut Out) -> Result<(), Error>) -> io::Result<()> {
        let sent = self.conn.send(write);
        sent.map_err(|e| broken(format!("{e:?}")))?;
        self.conn.flush().map(drop)
    }

    fn bind(&mut self, iface: Iface, name: u32) -> io::Result<u32> {
        let (registry, id) = (self.registry, self.id()?);
        let new = NewId {
            interface: iface.name(),
            version: 1,
            id,
        };
        self.say(|out| wl_registry::req::bind(out, registry, name, new))?;
        Ok(id)
    }

    /// Waits until xic has seen all that was said.
    fn round_trip(&mut self) -> io::Result<()> {
        let id = self.id()?;
        (self.synced, self.answered) = (id, false);
        self.say(|out| wl_display::req::sync(out, 1, id))?;
        let until = monotonic() + PATIENCE;
        let mut set = PollSet::default();
        while !self.answered {
            let left = until.saturating_sub(monotonic());
            if left.is_zero() {
                return Err(broken("xic does not answer"));
            }
            set.clear();
            set.watch(self.conn.as_fd(), self.conn.pending() > 0);
            set.wait(Some(left))?;
            if !self.read()? {
                return Err(broken("xic hung up"));
            }
        }
        Ok(())
    }

    /// Takes in what xic said; whether it is still there.
    fn read(&mut self) -> io::Result<bool> {
        if self.conn.flush().is_err() {
            return Ok(false);
        }
        let fill = self.conn.fill();
        let fill = fill.map_err(|e| broken(format!("{e:?}")))?;
        while self.next()? {}
        Ok(fill != Fill::Closed)
    }

    /// Takes in one message, if a whole one has arrived.
    fn next(&mut self) -> io::Result<bool> {
        let next = self.conn.next_message();
        let next = next.map_err(|e| broken(format!("{e:?}")))?;
        let Some(mut message) = next else {
            return Ok(false);
        };
        let (id, opcode, args) = (message.object, message.opcode, &mut message.args);
        if id == 1 {
            match wl_display::Event::parse(opcode, args).map_err(malformed)? {
                wl_display::Event::Error { message, .. } => return Err(broken(message)),
                // So few are made that none is needed again.
                wl_display::Event::DeleteId { .. } => {}
            }
        } else if id == self.registry {
            let event = wl_registry::Event::parse(opcode, args).map_err(malformed)?;
            if let wl_registry::Event::Global {
                name, interface, ..
            } = event
            {
                if interface == Iface::WlSeat.name() {
                    self.seat.get_or_insert(name);
                } else if interface == Iface::ExtDataControlManagerV1.name() {
                    self.manager.get_or_insert(name);
                }
            }
        } else if id == self.synced {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            self.answered = true;
        } else if id == self.source {
            match source::Event::parse(opcode, args).map_err(malformed)? {
                source::Event::Send { fd, .. } => self.paste(fd)?,
                source::Event::Cancelled => self.replaced = true,
            }
        }
        // What is left tells of the seat and of what others copied.
        Ok(true)
    }

    fn paste(&mut self, into: OwnedFd) -> io::Result<()> {
        never_wait(into.as_fd())?;
        if self.pastes.len() == PASTES {
            self.pastes.remove(0);
        }
        self.pastes.push(Paste {
            into: into.into(),
            written: 0,
        });
        Ok(())
    }

    /// Writes `picture` to whoever pastes, until something else is copied or
    /// xic is gone.
    pub fn serve(mut self, picture: &[u8]) -> io::Result<()> {
        let mut set = PollSet::default();
        let mut until = None;
        loop {
            self.pastes.retain_mut(|paste| paste.go_on(picture));
            if self.replaced && until.is_none() {
                until = Some(monotonic() + LAST_PASTES);
            }
            let left = until.map(|until| until.saturating_sub(monotonic()));
            if left.is_some_and(|left| self.pastes.is_empty() || left.is_zero()) {
                return Ok(());
            }
            set.clear();
            set.watch(self.conn.as_fd(), self.conn.pending() > 0);
            for paste in &self.pastes {
                set.watch_unread(paste.into.as_fd(), true);
            }
            set.wait(left)?;
            if set.readable(0) && !self.read()? {
                return Ok(());
            }
        }
    }
}
