//! One end of a Wayland socket: buffered messages in and out, with file
//! descriptors passed alongside. It owns the socket and its buffers; it does
//! not wait for the socket, and knows nothing about objects or interfaces.

mod incoming;
mod outgoing;
#[allow(unsafe_code)]
mod sys;

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

pub use incoming::{Fill, Incoming, Message, ReadError};
pub use outgoing::{Flush, Outgoing, SendError};

use crate::codec::{Error, Out};

/// The most descriptors one `sendmsg` carries, as libwayland does it.
pub const FDS_PER_SEND: usize = 28;
/// The most descriptors waiting in either direction. Received ones are claimed
/// as soon as their messages are dispatched, so a few sends' worth is plenty,
/// and it stays well below the process's descriptor limit (usually 1024), so
/// one peer cannot use that up.
pub const MAX_QUEUED_FDS: usize = 128;

#[derive(Debug)]
pub struct Conn {
    incoming: Incoming,
    outgoing: Outgoing,
}

impl Conn {
    /// Takes over `socket` and makes it non-blocking. `cap` is the most
    /// unsent bytes allowed to pile up.
    pub fn new(socket: UnixStream, cap: usize) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Conn {
            incoming: Incoming::new(),
            outgoing: Outgoing::new(socket, cap),
        })
    }

    /// The process id of the other end (`SO_PEERCRED`).
    pub fn peer_pid(&self) -> io::Result<i32> {
        sys::peer_pid(self.as_fd())
    }

    /// The bytes the last `fill` read, for recording them.
    pub fn last_read(&self) -> &[u8] {
        self.incoming.last_read()
    }

    /// The descriptors the last `fill` received, until their messages are
    /// parsed.
    pub fn last_read_fds(&self) -> impl Iterator<Item = &OwnedFd> {
        self.incoming.last_fds()
    }

    /// Puts bytes and descriptors in as if `fill` had read them, for
    /// replaying a recording.
    pub fn inject(
        &mut self,
        bytes: &[u8],
        fds: impl IntoIterator<Item = OwnedFd>,
    ) -> Result<(), ReadError> {
        self.incoming.inject(bytes, fds)
    }

    /// Unsent bytes waiting.
    pub fn pending(&self) -> usize {
        self.outgoing.pending()
    }

    /// Reads what the socket has, once.
    pub fn fill(&mut self) -> Result<Fill, ReadError> {
        self.incoming.fill(self.outgoing.socket())
    }

    /// The next complete message already read.
    pub fn next_message(&mut self) -> Result<Option<Message<'_>>, ReadError> {
        self.incoming.next_message()
    }

    /// Queues what `write` appends. See `Outgoing::send`.
    pub fn send(
        &mut self,
        write: impl FnOnce(&mut Out) -> Result<(), Error>,
    ) -> Result<(), SendError> {
        self.outgoing.send(write)
    }

    pub fn flush(&mut self) -> io::Result<Flush> {
        self.outgoing.flush()
    }

    /// Both halves at once, to answer a message while its arguments are
    /// still borrowed.
    pub fn split(&mut self) -> (&mut Incoming, &mut Outgoing) {
        (&mut self.incoming, &mut self.outgoing)
    }
}

impl AsFd for Conn {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.outgoing.socket().as_fd()
    }
}

#[cfg(test)]
mod tests;
