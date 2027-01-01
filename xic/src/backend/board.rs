//! A client of xic's own that sees and sets the clipboard without a window,
//! over `ext-data-control-v1`: for a screenshot that is to be pasted, and for
//! what keeps the copies. Only on a connection xic made for it.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::ids::{FIRST_SERVER_ID, Ids};
use wire::proto::{
    Iface, ext_data_control_device_v1 as device, ext_data_control_manager_v1 as manager,
    ext_data_control_offer_v1 as offer, ext_data_control_source_v1 as source, wl_callback,
    wl_display, wl_registry, xic_copies_v1 as copies,
};

use super::cpu_time::monotonic;
use super::poll::{PollSet, never_wait};
use crate::copying::Rules;

/// How long xic may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// Forms of one copy that are looked at: no program offers as many.
const FORMS: usize = 128;

fn broken(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("the clipboard: {what}"))
}

fn malformed(error: Error) -> io::Error {
    broken(format!("malformed event: {error:?}"))
}

/// What someone copied, and the forms it can be had in.
#[derive(Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: u32,
    pub kinds: Vec<String>,
}

#[derive(Debug)]
pub enum Heard {
    /// What is on the clipboard now, also when it was put there from here.
    Copied(Option<Offer>),
    /// Someone pastes what `source` offers, in this form.
    Paste {
        source: u32,
        kind: String,
        into: OwnedFd,
    },
    /// Something else was copied than what `source` offers, which is gone.
    Replaced(u32),
    /// What may be kept of it all from now on.
    Rules(Rules),
    /// Nothing is on the clipboard from here on, and nobody wanted that: what
    /// had it is gone.
    Left,
}

/// Someone pasting.
pub struct Paste {
    into: File,
    bytes: Arc<Vec<u8>>,
    written: usize,
}

impl Paste {
    pub fn new(into: OwnedFd, bytes: Arc<Vec<u8>>) -> io::Result<Self> {
        never_wait(into.as_fd())?;
        Ok(Paste {
            into: into.into(),
            bytes,
            written: 0,
        })
    }

    /// Writes what there is room for; whether there is more to write.
    pub fn go_on(&mut self) -> bool {
        while let Some(left) = self.bytes.get(self.written..).filter(|l| !l.is_empty()) {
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

impl AsFd for Paste {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.into.as_fd()
    }
}

pub struct Board {
    conn: Conn,
    ids: Ids,
    registry: u32,
    synced: u32,
    /// Whether xic answered the last sync.
    answered: bool,
    /// Names of the seat and of the clipboard's global.
    seat: Option<u32>,
    manager: Option<u32>,
    /// And of what tells what may be kept, and that one once it is asked.
    teller: Option<u32>,
    rules: u32,
    /// The bound manager, and the seat's clipboard.
    making: u32,
    device: u32,
    /// What was offered here and is there to paste still.
    sources: Vec<u32>,
    /// Offers xic has told of, but not yet what they are for.
    told: Vec<Offer>,
    heard: VecDeque<Heard>,
}

impl Board {
    pub fn open(socket: UnixStream) -> io::Result<Self> {
        let mut board = Board {
            conn: Conn::new(socket, 1 << 12)?,
            ids: Ids::client(),
            registry: 0,
            synced: 0,
            answered: false,
            seat: None,
            manager: None,
            teller: None,
            rules: 0,
            making: 0,
            device: 0,
            sources: Vec::new(),
            told: Vec::new(),
            heard: VecDeque::new(),
        };
        let registry = board.id()?;
        board.registry = registry;
        board.say(|out| wl_display::req::get_registry(out, 1, registry))?;
        board.round_trip()?;
        let (Some(seat), Some(manager)) = (board.seat, board.manager) else {
            return Err(broken("xic offers none"));
        };
        let seat = board.bind(Iface::WlSeat, seat)?;
        let making = board.bind(Iface::ExtDataControlManagerV1, manager)?;
        let device = board.id()?;
        (board.making, board.device) = (making, device);
        board.say(|out| manager::req::get_data_device(out, making, device, seat))?;
        Ok(board)
    }

    /// Hears from now on what may be kept.
    pub fn follow_rules(&mut self) -> io::Result<()> {
        let teller = self
            .teller
            .ok_or_else(|| broken("nothing says what to keep"))?;
        self.rules = self.bind(Iface::XicCopiesV1, teller)?;
        Ok(())
    }

    /// Takes away what is on the clipboard, whoever put it there.
    pub fn clear(&mut self) -> io::Result<()> {
        let device = self.device;
        self.say(|out| device::req::set_selection(out, device, None))
    }

    /// Puts something on the clipboard that can be had in these forms, in
    /// place of what was there. Who pastes is told of by the source returned.
    pub fn copy<'a>(&mut self, kinds: impl IntoIterator<Item = &'a str>) -> io::Result<u32> {
        let (making, device, source) = (self.making, self.device, self.id()?);
        self.say(|out| {
            manager::req::create_data_source(out, making, source)?;
            for kind in kinds {
                source::req::offer(out, source, kind)?;
            }
            device::req::set_selection(out, device, Some(source))
        })?;
        self.sources.push(source);
        Ok(source)
    }

    /// Has what is offered written in this form, to be read from the returned
    /// end without waiting.
    pub fn read_as(&mut self, offer: &Offer, kind: &str) -> io::Result<File> {
        let (from, into) = io::pipe()?;
        let from = OwnedFd::from(from);
        never_wait(from.as_fd())?;
        self.say(|out| offer::req::receive(out, offer.id, kind, into.into()))?;
        Ok(from.into())
    }

    /// No more is to be had of this.
    pub fn let_go(&mut self, offer: &Offer) -> io::Result<()> {
        self.say(|out| offer::req::destroy(out, offer.id))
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
    pub fn round_trip(&mut self) -> io::Result<()> {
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
            self.watch(&mut set);
            set.wait(Some(left))?;
            if !self.read()? {
                return Err(broken("xic hung up"));
            }
        }
        Ok(())
    }

    pub fn watch(&self, set: &mut PollSet) {
        set.watch(self.conn.as_fd(), self.conn.pending() > 0);
    }

    /// Takes in what xic said; whether it is still there.
    pub fn read(&mut self) -> io::Result<bool> {
        if self.conn.flush().is_err() {
            return Ok(false);
        }
        let fill = self.conn.fill();
        let fill = fill.map_err(|e| broken(format!("{e:?}")))?;
        while self.next()? {}
        Ok(fill != Fill::Closed)
    }

    /// The next of what was taken in.
    pub fn heard(&mut self) -> Option<Heard> {
        self.heard.pop_front()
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
                wl_display::Event::DeleteId { id } => {
                    // One that was never ours is xic's mistake, and harmless.
                    let _ = self.ids.release(id);
                }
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
                } else if interface == Iface::XicCopiesV1.name() {
                    self.teller.get_or_insert(name);
                }
            }
        } else if id == self.synced {
            wl_callback::Event::parse(opcode, args).map_err(malformed)?;
            self.answered = true;
        } else if id == self.rules {
            let event = copies::Event::parse(opcode, args).map_err(malformed)?;
            self.heard.push_back(match event {
                copies::Event::Rules { most, seconds } => Heard::Rules(Rules { most, seconds }),
                copies::Event::Left => Heard::Left,
            });
        } else if id == self.device {
            let event = device::Event::parse(opcode, args).map_err(malformed)?;
            self.device_says(event)?;
        } else if id >= FIRST_SERVER_ID {
            let offer::Event::Offer { mime_type } =
                offer::Event::parse(opcode, args).map_err(malformed)?;
            let told = self.told.iter_mut().find(|o| o.id == id);
            if let Some(offer) = told.filter(|o| o.kinds.len() < FORMS) {
                offer.kinds.push(mime_type.to_owned());
            }
        } else if let Some(at) = self.sources.iter().position(|&s| s == id) {
            match source::Event::parse(opcode, args).map_err(malformed)? {
                source::Event::Send { mime_type, fd } => self.heard.push_back(Heard::Paste {
                    source: id,
                    kind: mime_type.to_owned(),
                    into: fd,
                }),
                source::Event::Cancelled => {
                    self.sources.remove(at);
                    self.heard.push_back(Heard::Replaced(id));
                    self.say(|out| source::req::destroy(out, id))?;
                }
            }
        }
        // What is left tells of the seat.
        Ok(true)
    }

    fn device_says(&mut self, event: device::Event) -> io::Result<()> {
        let mut named = |id: u32| {
            let at = self.told.iter().position(|o| o.id == id);
            at.map(|at| self.told.swap_remove(at))
        };
        match event {
            device::Event::DataOffer { id } => self.told.push(Offer {
                id,
                kinds: Vec::new(),
            }),
            device::Event::Selection { id } => {
                let offer = id.and_then(&mut named);
                self.heard.push_back(Heard::Copied(offer));
            }
            // What is only marked was not copied.
            device::Event::PrimarySelection { id } => {
                if let Some(offer) = id.and_then(&mut named) {
                    self.let_go(&offer)?;
                }
            }
            device::Event::Finished => return Err(broken("xic offers it no more")),
        }
        Ok(())
    }
}
