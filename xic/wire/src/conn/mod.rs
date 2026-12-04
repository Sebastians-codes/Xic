//! One end of a Wayland socket: buffered messages in and out, with file
//! descriptors passed alongside. It owns the socket and its buffers; it does
//! not wait for the socket, and knows nothing about objects or interfaces.

mod incoming;
mod outgoing;
#[allow(unsafe_code)]
mod sys;

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

pub use incoming::{Fill, Incoming, Message, ReadError};
pub use outgoing::{Flush, Outgoing, SendError};

use crate::codec::{Error, Out};

/// The most descriptors one `sendmsg` carries, as libwayland does it.
pub const FDS_PER_SEND: usize = 28;
/// The most descriptors waiting in either direction.
pub const MAX_QUEUED_FDS: usize = 1024;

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
