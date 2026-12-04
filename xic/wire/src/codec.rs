//! The message format: `Args` reads one message body, `Out` appends messages.
//! It does no socket I/O. Every read is bounds-checked, because the bytes come
//! from clients.

use std::collections::VecDeque;
use std::os::fd::OwnedFd;

pub const HEADER_LEN: usize = 8;
pub const MAX_MESSAGE_LEN: usize = 4096;

/// A signed 24.8 fixed-point number, as sent on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fixed(pub i32);

/// A `new_id` that names its interface (`wl_registry.bind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewId<'a> {
    pub interface: &'a str,
    pub version: u32,
    pub id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    UnknownOpcode(u16),
    /// The body ends inside an argument.
    Truncated,
    /// Bytes are left after the last argument.
    TrailingBytes,
    /// Null where the protocol does not allow it.
    Null,
    /// A string without its NUL, with an inner NUL, or not UTF-8.
    BadString,
    MissingFd,
    /// The message would exceed `MAX_MESSAGE_LEN`.
    TooLong,
}

/// Reads the arguments of one message body, in order.
pub struct Args<'a, 'f> {
    body: &'a [u8],
    fds: &'f mut VecDeque<OwnedFd>,
}

impl<'a, 'f> Args<'a, 'f> {
    /// `body` is the message without its header; `fds` are the descriptors
    /// received and not yet claimed, oldest first.
    pub fn new(body: &'a [u8], fds: &'f mut VecDeque<OwnedFd>) -> Self {
        Args { body, fds }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let (taken, rest) = self.body.split_at_checked(length).ok_or(Error::Truncated)?;
        self.body = rest;
        Ok(taken)
    }

    pub fn uint(&mut self) -> Result<u32, Error> {
        let (word, rest) = self.body.split_first_chunk().ok_or(Error::Truncated)?;
        self.body = rest;
        Ok(u32::from_ne_bytes(*word))
    }

    pub fn int(&mut self) -> Result<i32, Error> {
        Ok(self.uint()?.cast_signed())
    }

    pub fn fixed(&mut self) -> Result<Fixed, Error> {
        Ok(Fixed(self.int()?))
    }

    pub fn object_opt(&mut self) -> Result<Option<u32>, Error> {
        Ok(Some(self.uint()?).filter(|&id| id != 0))
    }

    pub fn object(&mut self) -> Result<u32, Error> {
        self.object_opt()?.ok_or(Error::Null)
    }

    pub fn new_id(&mut self) -> Result<u32, Error> {
        self.object()
    }

    pub fn any_new_id(&mut self) -> Result<NewId<'a>, Error> {
        Ok(NewId {
            interface: self.string()?,
            version: self.uint()?,
            id: self.new_id()?,
        })
    }

    /// A length word, that many bytes, and padding to a multiple of 4.
    pub fn array(&mut self) -> Result<&'a [u8], Error> {
        let length = usize::try_from(self.uint()?).map_err(|_| Error::Truncated)?;
        let padded = length.checked_next_multiple_of(4).ok_or(Error::Truncated)?;
        Ok(&self.take(padded)?[..length])
    }

    pub fn string_opt(&mut self) -> Result<Option<&'a str>, Error> {
        let bytes = self.array()?;
        if bytes.is_empty() {
            return Ok(None);
        }
        let text = match bytes.split_last() {
            Some((0, text)) if !text.contains(&0) => text,
            _ => return Err(Error::BadString),
        };
        std::str::from_utf8(text)
            .map(Some)
            .map_err(|_| Error::BadString)
    }

    pub fn string(&mut self) -> Result<&'a str, Error> {
        self.string_opt()?.ok_or(Error::Null)
    }

    pub fn fd(&mut self) -> Result<OwnedFd, Error> {
        self.fds.pop_front().ok_or(Error::MissingFd)
    }

    /// Succeeds only if the whole body has been read.
    pub fn finish(&self) -> Result<(), Error> {
        if self.body.is_empty() {
            Ok(())
        } else {
            Err(Error::TrailingBytes)
        }
    }
}

/// Outgoing messages and the descriptors that travel with them.
#[derive(Debug, Default)]
pub struct Out {
    pub bytes: Vec<u8>,
    pub fds: VecDeque<OwnedFd>,
}

impl Out {
    /// Appends one message whose arguments `body` writes. On error nothing
    /// is appended.
    pub fn message(
        &mut self,
        object: u32,
        opcode: u16,
        body: impl FnOnce(&mut Body<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let start = self.bytes.len();
        let fds = self.fds.len();
        self.bytes.extend_from_slice(&object.to_ne_bytes());
        self.bytes.extend_from_slice(&[0; 4]);
        let written = body(&mut Body { out: self, start });
        match written {
            Ok(()) => {
                // `Body` keeps the message within MAX_MESSAGE_LEN.
                let size = (self.bytes.len() - start) as u32;
                let word = (size << 16) | u32::from(opcode);
                self.bytes[start + 4..start + HEADER_LEN].copy_from_slice(&word.to_ne_bytes());
            }
            Err(_) => {
                self.bytes.truncate(start);
                self.fds.truncate(fds);
            }
        }
        written
    }
}

/// Writes the arguments of the message `Out::message` is building.
pub struct Body<'o> {
    out: &'o mut Out,
    start: usize,
}

impl Body<'_> {
    fn room(&self, length: usize) -> Result<(), Error> {
        let used = self.out.bytes.len() - self.start;
        if length <= MAX_MESSAGE_LEN - used {
            Ok(())
        } else {
            Err(Error::TooLong)
        }
    }

    pub fn uint(&mut self, value: u32) -> Result<(), Error> {
        self.room(4)?;
        self.out.bytes.extend_from_slice(&value.to_ne_bytes());
        Ok(())
    }

    pub fn int(&mut self, value: i32) -> Result<(), Error> {
        self.uint(value.cast_unsigned())
    }

    pub fn fixed(&mut self, value: Fixed) -> Result<(), Error> {
        self.int(value.0)
    }

    pub fn object_opt(&mut self, id: Option<u32>) -> Result<(), Error> {
        self.uint(id.unwrap_or(0))
    }

    pub fn object(&mut self, id: u32) -> Result<(), Error> {
        if id == 0 {
            return Err(Error::Null);
        }
        self.uint(id)
    }

    pub fn new_id(&mut self, id: u32) -> Result<(), Error> {
        self.object(id)
    }

    pub fn any_new_id(&mut self, new: NewId<'_>) -> Result<(), Error> {
        self.string(new.interface)?;
        self.uint(new.version)?;
        self.new_id(new.id)
    }

    /// Writes `data`, then `nul` zero bytes, as one length-prefixed block.
    fn block(&mut self, data: &[u8], nul: usize) -> Result<(), Error> {
        if data.len() > MAX_MESSAGE_LEN {
            return Err(Error::TooLong);
        }
        let length = data.len() + nul;
        let padded = length.next_multiple_of(4);
        self.room(4 + padded)?;
        self.uint(length as u32)?;
        self.out.bytes.extend_from_slice(data);
        let end = self.out.bytes.len() + padded - data.len();
        self.out.bytes.resize(end, 0);
        Ok(())
    }

    pub fn array(&mut self, data: &[u8]) -> Result<(), Error> {
        self.block(data, 0)
    }

    pub fn string(&mut self, text: &str) -> Result<(), Error> {
        if text.as_bytes().contains(&0) {
            return Err(Error::BadString);
        }
        self.block(text.as_bytes(), 1)
    }

    pub fn string_opt(&mut self, text: Option<&str>) -> Result<(), Error> {
        match text {
            Some(text) => self.string(text),
            None => self.uint(0),
        }
    }

    pub fn fd(&mut self, fd: OwnedFd) -> Result<(), Error> {
        self.out.fds.push_back(fd);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
