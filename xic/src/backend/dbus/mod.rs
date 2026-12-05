//! Our connection to a message bus: logging in, calls that wait for their
//! reply, and what the bus says of itself meanwhile, with the descriptors
//! that come along. The bytes are the `dbus` crate's.

mod socket;

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use dbus::auth::{self, Auth, Step};
use dbus::{Kind, Message, message};

pub use socket::{receive, send};

/// How long a call may take: logind answers at once.
const PATIENCE: Duration = Duration::from_secs(5);
/// The most descriptors kept for messages not yet whole.
const MOST_WAITING: usize = 64;
/// The most messages kept until asked for.
const MOST_KEPT: usize = 256;
/// The most bytes waiting for the bus to take them.
const MOST_UNSENT: usize = 64 * 1024;

/// A message and the descriptors that came with it.
#[derive(Debug)]
pub struct Received {
    pub message: Message,
    pub descriptors: Vec<OwnedFd>,
}

#[derive(Debug)]
pub struct Bus {
    socket: UnixStream,
    inbound: Vec<u8>,
    /// What the socket had no room for yet.
    outbound: Vec<u8>,
    descriptors: VecDeque<OwnedFd>,
    /// Heard while a reply was waited for, oldest first.
    kept: VecDeque<Received>,
    serial: u32,
}

fn broken(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("message bus: {what}"))
}

/// The system bus's socket: what `address` names, else the usual one.
pub fn system_socket(address: Option<&str>) -> PathBuf {
    let named = address.and_then(|a| a.split(';').find_map(|one| one.strip_prefix("unix:path=")));
    let named = named.map(|path| path.split(',').next().unwrap_or(path));
    PathBuf::from(named.unwrap_or("/run/dbus/system_bus_socket"))
}

impl Bus {
    /// Logs in over `socket` as `uid`; `Hello` is the caller's first call.
    pub fn login(socket: UnixStream, uid: u32) -> io::Result<Bus> {
        socket.set_nonblocking(true)?;
        let mut bus = Bus {
            socket,
            inbound: Vec::new(),
            outbound: Vec::new(),
            descriptors: VecDeque::new(),
            kept: VecDeque::new(),
            serial: 0,
        };
        bus.write(&auth::begin(uid))?;
        let mut auth = Auth::default();
        let deadline = Instant::now() + PATIENCE;
        loop {
            match auth.step(&bus.inbound).map_err(broken)? {
                Step::Wait => bus.wait(deadline)?,
                Step::Send(line) => {
                    bus.inbound.clear();
                    bus.write(&line)?;
                }
                Step::Done { send, read } => {
                    bus.inbound.drain(..read);
                    bus.write(&send)?;
                    return Ok(bus);
                }
            }
        }
    }

    /// Sends `bytes` and what waits before them, waiting for room: only
    /// while nothing else waits for us.
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.queue(bytes)?;
        self.drain()
    }

    fn drain(&mut self) -> io::Result<()> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.flush()?;
            if !self.unsent() {
                return Ok(());
            }
            socket::wait(self.socket.as_fd(), true, deadline)?;
        }
    }

    fn queue(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.outbound.len() + bytes.len() > MOST_UNSENT {
            return Err(broken("it takes nothing in any more"));
        }
        self.outbound.extend_from_slice(bytes);
        Ok(())
    }

    /// Sends what waits, as far as there is room, without waiting.
    pub fn flush(&mut self) -> io::Result<()> {
        while self.unsent() {
            match send(self.socket.as_fd(), &self.outbound, &[]) {
                Ok(sent) => drop(self.outbound.drain(..sent)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Whether something waits for room on the socket.
    pub fn unsent(&self) -> bool {
        !self.outbound.is_empty()
    }

    /// Reads what has arrived; false when there is nothing more.
    fn read(&mut self) -> io::Result<bool> {
        let mut room = [0; 4096];
        match receive(self.socket.as_fd(), &mut room, &mut self.descriptors) {
            Ok(0) => Err(broken("it hung up")),
            Ok(count) if self.descriptors.len() > MOST_WAITING => {
                Err(broken(format!("{count} bytes and too many descriptors")))
            }
            Ok(count) => {
                self.inbound.extend_from_slice(&room[..count]);
                Ok(true)
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Waits until something can be read, and reads it.
    fn wait(&mut self, deadline: Instant) -> io::Result<()> {
        socket::wait(self.socket.as_fd(), false, deadline)?;
        self.read().map(drop)
    }

    /// The next whole message among what has been read.
    fn next(&mut self) -> io::Result<Option<Received>> {
        let Some(length) = message::length(&self.inbound).map_err(broken)? else {
            return Ok(None);
        };
        let Some(bytes) = self.inbound.get(..length) else {
            return Ok(None);
        };
        let message = message::parse(bytes).map_err(broken)?;
        self.inbound.drain(..length);
        let count = message.descriptors as usize;
        if count > self.descriptors.len() {
            return Err(broken("a message without its descriptors"));
        }
        let descriptors = self.descriptors.drain(..count).collect();
        Ok(Some(Received {
            message,
            descriptors,
        }))
    }

    /// Sends `message` without waiting: what the socket has no room for goes
    /// with a later [`Bus::flush`]. Returns the serial it goes with.
    pub fn send(&mut self, mut message: Message) -> io::Result<u32> {
        self.serial = self.serial.checked_add(1).unwrap_or(1);
        message.serial = self.serial;
        self.queue(&message.encode())?;
        self.flush()?;
        Ok(self.serial)
    }

    /// Calls and waits for the reply. An error from the other end is one.
    pub fn call(&mut self, message: Message) -> io::Result<Received> {
        let member = message.member.clone();
        let serial = self.send(message)?;
        self.drain()?;
        let deadline = Instant::now() + PATIENCE;
        loop {
            while let Some(got) = self.next()? {
                if got.message.reply_serial != Some(serial) {
                    self.keep(got)?;
                    continue;
                }
                return match got.message.kind {
                    Kind::Return => Ok(got),
                    _ => {
                        let why = refusal(&got.message);
                        Err(io::Error::other(format!("{member} refused: {why}")))
                    }
                };
            }
            self.wait(deadline)?;
        }
    }

    fn keep(&mut self, got: Received) -> io::Result<()> {
        if self.kept.len() >= MOST_KEPT {
            return Err(broken("it says more than we take in"));
        }
        self.kept.push_back(got);
        Ok(())
    }

    /// The next message heard, without waiting: those kept first.
    pub fn heard(&mut self) -> io::Result<Option<Received>> {
        loop {
            if let Some(got) = self.kept.pop_front() {
                return Ok(Some(got));
            }
            if let Some(got) = self.next()? {
                return Ok(Some(got));
            }
            if !self.read()? {
                return Ok(None);
            }
        }
    }

    /// Whether something heard waits to be taken, though the socket may have
    /// nothing more: kept from a call, or read along with its reply.
    pub fn waiting(&self) -> bool {
        let whole = match message::length(&self.inbound) {
            Ok(length) => length.is_some_and(|l| l <= self.inbound.len()),
            // Taking it says what is wrong.
            Err(_) => true,
        };
        whole || !self.kept.is_empty()
    }
}

impl AsFd for Bus {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

/// What an error reply says: its name and, if it has one, its text.
pub fn refusal(error: &Message) -> String {
    let text = match error.signature.starts_with('s') {
        true => error.arguments().string().unwrap_or(""),
        false => "",
    };
    format!("{} {text}", error.error)
}

#[cfg(test)]
mod tests;
