//! The receiving half: bytes and descriptors read from the socket, cut into
//! messages.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use super::{MAX_QUEUED_FDS, sys};
use crate::codec::{Args, HEADER_LEN, MAX_MESSAGE_LEN};

const BUFFER_LEN: usize = 2 * MAX_MESSAGE_LEN;

#[derive(Debug)]
pub enum ReadError {
    Io(io::Error),
    /// A size below the header, above the maximum or not a multiple of 4.
    BadSize(usize),
    /// More descriptors than we hold for one peer.
    TooManyFds,
    /// Injected bytes that do not fit beside the unread ones.
    NoRoom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Read,
    /// Nothing to read now.
    WouldBlock,
    /// No room until messages are taken with `next_message`.
    Full,
    /// The peer closed the connection.
    Closed,
}

/// One message; `args` reads its arguments.
pub struct Message<'a> {
    pub object: u32,
    pub opcode: u16,
    pub body: &'a [u8],
    pub args: Args<'a, 'a>,
}

impl Message<'_> {
    /// Its bytes on the wire, header included.
    pub fn length(&self) -> usize {
        HEADER_LEN + self.body.len()
    }
}

#[derive(Debug)]
pub struct Incoming {
    buffer: Box<[u8]>,
    /// The unread bytes are `buffer[start..end]`.
    start: usize,
    end: usize,
    /// How many of those the last read appended.
    last: usize,
    fds: VecDeque<OwnedFd>,
    /// How many descriptors the last read appended.
    last_fds: usize,
}

impl Incoming {
    pub(super) fn new() -> Self {
        Incoming {
            buffer: vec![0; BUFFER_LEN].into_boxed_slice(),
            start: 0,
            end: 0,
            last: 0,
            last_fds: 0,
            fds: VecDeque::with_capacity(2 * super::FDS_PER_SEND),
        }
    }

    /// Moves the unread bytes to the front, ready for more.
    fn compact(&mut self) {
        self.buffer.copy_within(self.start..self.end, 0);
        self.end -= self.start;
        self.start = 0;
        (self.last, self.last_fds) = (0, 0);
    }

    pub(super) fn fill(&mut self, socket: &UnixStream) -> Result<Fill, ReadError> {
        self.compact();
        if self.end == BUFFER_LEN {
            return Ok(Fill::Full);
        }
        let queued = self.fds.len();
        let free = &mut self.buffer[self.end..];
        let received = match sys::receive(socket.as_fd(), free, &mut self.fds) {
            Ok(received) => received,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(Fill::WouldBlock),
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => return Ok(Fill::Closed),
            Err(e) => return Err(ReadError::Io(e)),
        };
        if received.truncated || self.fds.len() > MAX_QUEUED_FDS {
            return Err(ReadError::TooManyFds);
        }
        self.end += received.length;
        self.last = received.length;
        self.last_fds = self.fds.len() - queued;
        Ok(match received.length {
            0 => Fill::Closed,
            _ => Fill::Read,
        })
    }

    pub(super) fn inject(
        &mut self,
        bytes: &[u8],
        fds: impl IntoIterator<Item = OwnedFd>,
    ) -> Result<(), ReadError> {
        self.compact();
        let free = self.buffer.get_mut(self.end..self.end + bytes.len());
        let free = free.ok_or(ReadError::NoRoom)?;
        free.copy_from_slice(bytes);
        let queued = self.fds.len();
        self.fds.extend(fds);
        if self.fds.len() > MAX_QUEUED_FDS {
            return Err(ReadError::TooManyFds);
        }
        (self.end, self.last) = (self.end + bytes.len(), bytes.len());
        self.last_fds = self.fds.len() - queued;
        Ok(())
    }

    pub(super) fn last_fds(&self) -> impl Iterator<Item = &OwnedFd> {
        self.fds
            .range(self.fds.len().saturating_sub(self.last_fds)..)
    }

    pub(super) fn last_read(&self) -> &[u8] {
        &self.buffer[self.end - self.last..self.end]
    }

    /// Has the message just taken, `length` long, come again. It must have
    /// brought no descriptors.
    pub fn unread(&mut self, length: usize) {
        self.start = self.start.saturating_sub(length);
    }

    /// The next complete message, or `None` until more is read. After an
    /// error the stream cannot be followed any further.
    pub fn next_message(&mut self) -> Result<Option<Message<'_>>, ReadError> {
        let unread = &self.buffer[self.start..self.end];
        let Some((header, _)) = unread.split_first_chunk::<HEADER_LEN>() else {
            return Ok(None);
        };
        let [a, b, c, d, e, f, g, h] = *header;
        let word = u32::from_ne_bytes([e, f, g, h]);
        let size = (word >> 16) as usize;
        if !(HEADER_LEN..=MAX_MESSAGE_LEN).contains(&size) || !size.is_multiple_of(4) {
            return Err(ReadError::BadSize(size));
        }
        let Some(message) = unread.get(..size) else {
            return Ok(None);
        };
        self.start += size;
        let body = &message[HEADER_LEN..];
        Ok(Some(Message {
            object: u32::from_ne_bytes([a, b, c, d]),
            opcode: word as u16,
            body,
            args: Args::new(body, &mut self.fds),
        }))
    }
}
