//! The recording file: a header, then records, each a length and that many
//! bytes. All numbers are little-endian. Everything read is checked, since a
//! file can be cut short or damaged.

use std::fmt;
use std::time::Duration;

use layout::Size;

use crate::backend::Event;
use crate::desktop;
use crate::server::{MOST_TYPES, Motion, Trust};

const MAGIC: &[u8; 6] = b"XICREC";
/// Raised whenever the meaning of the bytes changes.
pub const VERSION: u32 = 3;

/// More bytes than one read of a socket brings.
const MOST_BYTES: usize = 2 * 4096;
const MOST_FDS: usize = wire::conn::MAX_QUEUED_FDS;
/// The largest descriptor we stand in for.
pub(super) const MOST_FD_SIZE: u64 = 1 << 31;
/// The widest or highest monitor a recording may claim.
const MOST_PIXELS: i32 = 1 << 16;

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub options: desktop::Options,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Record<'a> {
    Connect {
        number: u64,
        trust: Trust,
    },
    /// What one read of a client's socket brought; of descriptors, their
    /// sizes.
    Read {
        number: u64,
        bytes: &'a [u8],
        fds: Vec<u64>,
    },
    Gone {
        number: u64,
    },
    /// The compositor showed a frame.
    Frame,
    /// A client's surface came into sight or left it.
    Shown {
        number: u64,
        surface: u32,
        shown: bool,
    },
    Clock(Duration),
    Due,
    Event(Event),
    /// What a held commit waited for happened.
    Ready {
        number: u64,
    },
    /// The backend gave a keymap; of its descriptor, only the size counts.
    Keymap(u32),
    /// The host's selection of a board (0 the clipboard, 1 the primary).
    HostSelection {
        board: u8,
        types: Option<Vec<String>>,
    },
    /// The host wanted what our clients copied.
    HostWants {
        board: u8,
        kind: String,
    },
    Entropy([u8; 16]),
    /// `xic set` changed a setting.
    Set {
        key: String,
        value: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    NotARecording,
    /// Written by a version of xic with another format.
    Version(u32),
    /// The file ends inside the header or a record (counted from 1).
    Truncated(usize),
    Corrupt(usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotARecording => f.write_str("not an xic recording"),
            Error::Version(found) => {
                write!(f, "recording format {found}, this xic reads {VERSION}")
            }
            Error::Truncated(at) => write!(f, "the file ends inside record {at}"),
            Error::Corrupt(at) => write!(f, "record {at} is damaged"),
        }
    }
}

impl std::error::Error for Error {}

pub fn header(out: &mut Vec<u8>, header: &Header) {
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&header.options.demo.to_le_bytes());
    out.push(u8::from(header.options.alt_is_mod));
}

pub fn record(out: &mut Vec<u8>, record: &Record<'_>) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    match record {
        Record::Connect { number, trust } => {
            out.push(1);
            put64(out, *number);
            out.push(u8::from(*trust == Trust::Trusted));
        }
        Record::Read { number, bytes, fds } => {
            out.push(2);
            put64(out, *number);
            put32(out, bytes.len() as u32);
            out.extend_from_slice(bytes);
            put32(out, fds.len() as u32);
            fds.iter().for_each(|&size| put64(out, size));
        }
        Record::Gone { number } => {
            out.push(3);
            put64(out, *number);
        }
        Record::Clock(now) => {
            out.push(4);
            put_time(out, *now);
        }
        Record::Due => out.push(5),
        Record::Ready { number } => {
            out.push(13);
            put64(out, *number);
        }
        Record::Event(event) => {
            out.push(6);
            put_event(out, *event);
        }
        Record::Frame => out.push(7),
        Record::HostSelection { board, types } => {
            out.push(10);
            out.push(*board);
            match types {
                None => put32(out, u32::MAX),
                Some(types) => {
                    put32(out, types.len() as u32);
                    types.iter().for_each(|t| put_text(out, t));
                }
            }
        }
        Record::HostWants { board, kind } => {
            out.push(11);
            out.push(*board);
            put_text(out, kind);
        }
        Record::Entropy(bytes) => {
            out.push(12);
            out.extend_from_slice(bytes);
        }
        Record::Set { key, value } => {
            out.push(14);
            put_text(out, key);
            put_text(out, value);
        }
        Record::Keymap(size) => {
            out.push(9);
            put32(out, *size);
        }
        Record::Shown {
            number,
            surface,
            shown,
        } => {
            out.push(8);
            put64(out, *number);
            put32(out, *surface);
            put32(out, u32::from(*shown));
        }
    }
    let length = (out.len() - start - 4) as u32;
    out[start..start + 4].copy_from_slice(&length.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    put32(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

/// Nanoseconds; some five centuries fit.
fn put_time(out: &mut Vec<u8>, time: Duration) {
    put64(out, u64::try_from(time.as_nanos()).unwrap_or(u64::MAX));
}

fn put_event(out: &mut Vec<u8>, event: Event) {
    let mut tagged = |tag: u8, words: &[u32]| {
        out.push(tag);
        words.iter().for_each(|&w| put32(out, w));
    };
    match event {
        Event::Resized(s) => tagged(0, &[s.w.cast_unsigned(), s.h.cast_unsigned()]),
        Event::Modifiers(mask) => tagged(1, &[mask]),
        Event::FocusLost => tagged(2, &[]),
        Event::Key { code, pressed } => tagged(3, &[code, pressed.into()]),
        Event::Wheel { down } => tagged(4, &[down.into()]),
        Event::Frame => tagged(5, &[]),
        Event::Closed => tagged(6, &[]),
        Event::Pointer { x, y } => tagged(7, &[x.cast_unsigned(), y.cast_unsigned()]),
        Event::PointerLeft => tagged(8, &[]),
        Event::RepeatInfo { rate, delay } => {
            tagged(9, &[rate]);
            put_time(out, delay);
        }
        Event::ModifierState {
            depressed,
            latched,
            locked,
            group,
        } => tagged(10, &[depressed, latched, locked, group]),
        Event::Button { code, pressed } => tagged(11, &[code, pressed.into()]),
        Event::Axis { horizontal, value } => {
            tagged(12, &[horizontal.into(), value.cast_unsigned()]);
        }
        Event::Composed { picture } => tagged(13, &[picture]),
        Event::Presented {
            picture,
            at,
            refresh,
            sequence,
            flags,
        } => {
            let (high, low) = ((sequence >> 32) as u32, sequence as u32);
            tagged(14, &[picture, refresh, flags, high, low]);
            put_time(out, at);
        }
        Event::Discarded { picture } => tagged(15, &[picture]),
        Event::Covered => tagged(17, &[]),
        Event::Reading => tagged(18, &[]),
        Event::Drawn => tagged(19, &[]),
        Event::Relative(m) => {
            let [x, y] = m.by.map(i32::cast_unsigned);
            let [rx, ry] = m.raw.map(i32::cast_unsigned);
            let (high, low) = ((m.time >> 32) as u32, m.time as u32);
            tagged(16, &[high, low, x, y, rx, ry]);
        }
    }
}

/// The unread bytes of one record or of the file.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[b]| b)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.u32().map(u32::cast_signed)
    }

    fn u64(&mut self) -> Option<u64> {
        self.array().map(u64::from_le_bytes)
    }

    fn time(&mut self) -> Option<Duration> {
        self.u64().map(Duration::from_nanos)
    }

    fn flag(&mut self) -> Option<bool> {
        match self.u32()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

/// The header and all records of a file.
pub fn parse(file: &[u8]) -> Result<(Header, Vec<Record<'_>>), Error> {
    let mut rest = Bytes(file);
    if rest.take(MAGIC.len()) != Some(MAGIC) {
        return Err(Error::NotARecording);
    }
    let version = rest.u32().ok_or(Error::Truncated(0))?;
    if version != VERSION {
        return Err(Error::Version(version));
    }
    let demo = rest.u32().ok_or(Error::Truncated(0))?;
    let alt = rest.u8().ok_or(Error::Truncated(0))?;
    if demo > crate::args::MAX_DEMO || alt > 1 {
        return Err(Error::Corrupt(0));
    }
    let options = desktop::Options {
        demo,
        alt_is_mod: alt == 1,
    };
    let mut records = Vec::new();
    while !rest.0.is_empty() {
        let at = records.len() + 1;
        let length = rest.u32().ok_or(Error::Truncated(at))?;
        let body = rest.take(length as usize).ok_or(Error::Truncated(at))?;
        let mut body = Bytes(body);
        let found = one(&mut body).filter(|_| body.0.is_empty());
        records.push(found.ok_or(Error::Corrupt(at))?);
    }
    Ok((Header { options }, records))
}

fn one<'a>(body: &mut Bytes<'a>) -> Option<Record<'a>> {
    Some(match body.u8()? {
        1 => Record::Connect {
            number: body.u64()?,
            trust: match body.u8()? {
                0 => Trust::Untrusted,
                1 => Trust::Trusted,
                _ => return None,
            },
        },
        2 => read(body)?,
        3 => Record::Gone {
            number: body.u64()?,
        },
        4 => Record::Clock(body.time()?),
        5 => Record::Due,
        6 => Record::Event(event(body)?),
        7 => Record::Frame,
        13 => Record::Ready {
            number: body.u64()?,
        },
        9 => Record::Keymap(body.u32()?),
        10 => {
            let board = body.u8().filter(|&b| b <= 1)?;
            let types = match body.u32()? {
                u32::MAX => None,
                count if count as usize <= MOST_TYPES => {
                    Some((0..count).map(|_| text(body)).collect::<Option<_>>()?)
                }
                _ => return None,
            };
            Record::HostSelection { board, types }
        }
        11 => Record::HostWants {
            board: body.u8().filter(|&b| b <= 1)?,
            kind: text(body)?,
        },
        12 => Record::Entropy(body.take(16)?.try_into().ok()?),
        14 => Record::Set {
            key: text(body)?,
            value: text(body)?,
        },
        8 => Record::Shown {
            number: body.u64()?,
            surface: body.u32()?,
            shown: body.flag()?,
        },
        _ => return None,
    })
}

/// A string as the wire could carry it.
fn text(body: &mut Bytes<'_>) -> Option<String> {
    let length = body.u32()? as usize;
    let bytes = body.take(length).filter(|b| b.len() <= MOST_BYTES)?;
    String::from_utf8(bytes.to_vec()).ok()
}

fn read<'a>(body: &mut Bytes<'a>) -> Option<Record<'a>> {
    let number = body.u64()?;
    let length = body.u32()? as usize;
    let bytes = body.take(length).filter(|b| b.len() <= MOST_BYTES)?;
    let count = body.u32()? as usize;
    if count > MOST_FDS {
        return None;
    }
    let size = |_| body.u64().filter(|&s| s <= MOST_FD_SIZE);
    let fds = (0..count).map(size).collect::<Option<_>>()?;
    Some(Record::Read { number, bytes, fds })
}

fn event(body: &mut Bytes<'_>) -> Option<Event> {
    let side = |v: i32| (1..=MOST_PIXELS).contains(&v).then_some(v);
    Some(match body.u8()? {
        0 => Event::Resized(Size {
            w: side(body.i32()?)?,
            h: side(body.i32()?)?,
        }),
        1 => Event::Modifiers(body.u32()?),
        2 => Event::FocusLost,
        3 => Event::Key {
            code: body.u32()?,
            pressed: body.flag()?,
        },
        4 => Event::Wheel { down: body.flag()? },
        5 => Event::Frame,
        6 => Event::Closed,
        7 => Event::Pointer {
            x: body.i32()?,
            y: body.i32()?,
        },
        8 => Event::PointerLeft,
        9 => Event::RepeatInfo {
            rate: body.u32()?,
            delay: body.time()?,
        },
        10 => Event::ModifierState {
            depressed: body.u32()?,
            latched: body.u32()?,
            locked: body.u32()?,
            group: body.u32()?,
        },
        11 => Event::Button {
            code: body.u32()?,
            pressed: body.flag()?,
        },
        12 => Event::Axis {
            horizontal: body.flag()?,
            value: body.i32()?,
        },
        13 => Event::Composed {
            picture: body.u32()?,
        },
        14 => presented(body)?,
        15 => Event::Discarded {
            picture: body.u32()?,
        },
        17 => Event::Covered,
        18 => Event::Reading,
        19 => Event::Drawn,
        16 => Event::Relative(Motion {
            time: u64::from(body.u32()?) << 32 | u64::from(body.u32()?),
            by: [body.i32()?, body.i32()?],
            raw: [body.i32()?, body.i32()?],
        }),
        _ => return None,
    })
}

fn presented(body: &mut Bytes<'_>) -> Option<Event> {
    let (picture, refresh, flags) = (body.u32()?, body.u32()?, body.u32()?);
    let sequence = u64::from(body.u32()?) << 32 | u64::from(body.u32()?);
    Some(Event::Presented {
        picture,
        at: body.time()?,
        refresh,
        sequence,
        flags,
    })
}

#[cfg(test)]
mod tests;
