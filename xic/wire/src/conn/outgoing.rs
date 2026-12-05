//! The sending half: queued messages, capped so a peer that stops reading
//! cannot grow our memory.

use std::io;
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

use super::{FDS_PER_SEND, MAX_QUEUED_FDS, sys};
use crate::codec::{Error, MAX_MESSAGE_LEN, Out};

#[derive(Debug)]
pub enum SendError {
    /// A message could not be encoded; nothing from that send was queued.
    Message(Error),
    Io(io::Error),
    /// The peer is too far behind: disconnect it.
    Overflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    Done,
    /// The socket is full; flush again when it is writable.
    Pending,
}

#[derive(Debug)]
pub struct Outgoing {
    socket: UnixStream,
    out: Out,
    /// Bytes at the front of `out` already on the socket.
    sent: usize,
    cap: usize,
    overflowed: bool,
}

impl Outgoing {
    pub(super) fn new(socket: UnixStream, cap: usize) -> Self {
        let mut out = Out::default();
        out.bytes.reserve(2 * MAX_MESSAGE_LEN);
        out.fds.reserve(FDS_PER_SEND);
        Outgoing {
            socket,
            out,
            sent: 0,
            cap,
            overflowed: false,
        }
    }

    pub(super) fn socket(&self) -> &UnixStream {
        &self.socket
    }

    /// Bytes queued and not yet on the socket.
    pub fn pending(&self) -> usize {
        self.out.bytes.len() - self.sent
    }

    /// Descriptors queued and not yet on the socket.
    pub fn queued_fds(&self) -> usize {
        self.out.fds.len()
    }

    /// Queues what `write` appends, flushing only if that would pass the cap.
    /// Once over the cap, every later send fails too.
    pub fn send(
        &mut self,
        write: impl FnOnce(&mut Out) -> Result<(), Error>,
    ) -> Result<(), SendError> {
        if self.overflowed {
            return Err(SendError::Overflow);
        }
        // Only once that frees half: a long queue behind a slow peer is not
        // moved along for every message.
        if self.sent > self.out.bytes.len() / 2 {
            self.out.bytes.drain(..self.sent);
            self.sent = 0;
        }
        let (bytes, fds) = (self.out.bytes.len(), self.out.fds.len());
        if let Err(error) = write(&mut self.out) {
            self.out.bytes.truncate(bytes);
            self.out.fds.truncate(fds);
            return Err(SendError::Message(error));
        }
        if self.over() {
            self.flush().map_err(SendError::Io)?;
            self.overflowed = self.over();
        }
        if self.overflowed {
            Err(SendError::Overflow)
        } else {
            Ok(())
        }
    }

    fn over(&self) -> bool {
        self.pending() > self.cap || self.out.fds.len() > MAX_QUEUED_FDS
    }

    /// Writes as much as the socket takes now.
    pub fn flush(&mut self) -> io::Result<Flush> {
        while self.pending() > 0 {
            let mut fds: [RawFd; FDS_PER_SEND] = [-1; FDS_PER_SEND];
            let count = self.out.fds.len().min(FDS_PER_SEND);
            for (slot, fd) in fds.iter_mut().zip(&self.out.fds) {
                *slot = fd.as_raw_fd();
            }
            // Descriptors may arrive before their message but never after
            // it, so while some must wait, send as few bytes as possible.
            let length = if self.out.fds.len() > count {
                1
            } else {
                self.pending()
            };
            let bytes = &self.out.bytes[self.sent..self.sent + length];
            match sys::send(self.socket.as_fd(), bytes, &fds[..count]) {
                Ok(written) => {
                    self.sent += written;
                    self.out.fds.drain(..count);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(Flush::Pending),
                Err(e) => return Err(e),
            }
        }
        self.out.bytes.clear();
        self.sent = 0;
        Ok(Flush::Done)
    }
}
