//! The recording file: a header, then records, each a length and that many
//! bytes. All numbers are little-endian. Everything read is checked, since a
//! file can be cut short or damaged.

use std::fmt;
use std::time::Duration;

use crate::backend::Event;
use crate::desktop::{self, Plug};
use crate::modes::Mode;
use crate::server::{Answer, HostDrag, MOST_TYPES, Trust};
use crate::surface::dmabuf::Offered;

mod drag;
mod event;
mod gesture;
mod monitors;
mod sharing;

use event::{event, put_event};

const MAGIC: &[u8; 6] = b"XICREC";
/// Raised whenever the meaning of the bytes changes.
pub const VERSION: u32 = 6;

/// More bytes than one read of a socket brings.
const MOST_BYTES: usize = 2 * 4096;
const MOST_FDS: usize = wire::conn::MAX_QUEUED_FDS;
/// The largest descriptor we stand in for.
pub(super) const MOST_FD_SIZE: u64 = 1 << 31;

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
    /// The same of a monitor the backend plugged in.
    Monitor {
        monitor: u32,
        event: Event,
    },
    Plug(Box<Plug>),
    Unplug(u32),
    /// What the display of a monitor offers.
    Modes {
        monitor: u32,
        modes: Vec<Mode>,
    },
    /// The screen was covered with no locker yet.
    Cover,
    Rules,
    /// The client was found to stand for many programs.
    Proxy {
        number: u64,
    },
    /// The windows about to come back after a restart, as text.
    Reopen(String),
    /// The client came by this start of those.
    Started {
        number: u64,
        start: u32,
    },
    /// A buffer a held commit of a `wl_surface` waited for is ready.
    Ready {
        number: u64,
        surface: u32,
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
    /// What the host said of a drag; of its descriptor, nothing counts.
    HostDrag(HostDrag<()>),
    Entropy([u8; 16]),
    /// `xic set` changed a setting.
    Set {
        key: String,
        value: String,
    },
    /// The renderer's DRM node and the formats clients may share as dmabufs
    /// from now on.
    Offer {
        device: u64,
        formats: Vec<Offered>,
    },
    /// Clients may synchronize explicitly from now on.
    Timelines,
    /// Whether what draws the monitor can blur from now on.
    Blurs(bool),
    /// What the system answered while the record before was run.
    Answer(Answer),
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
            out.push(match trust {
                Trust::Untrusted => 0,
                Trust::Trusted => 1,
                Trust::Portal => 2,
            });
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
        Record::Ready { number, surface } => {
            out.push(13);
            put64(out, *number);
            put32(out, *surface);
        }
        Record::Event(event) => {
            out.push(6);
            put_event(out, *event);
        }
        Record::Monitor { monitor, event } => monitors::put_event_of(out, *monitor, *event),
        Record::Plug(plug) => monitors::put_plug(out, plug),
        Record::Modes { monitor, modes } => monitors::put_modes(out, *monitor, modes),
        Record::Unplug(number) => {
            out.push(22);
            put32(out, *number);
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
        Record::HostDrag(said) => drag::put(out, said),
        Record::Entropy(bytes) => {
            out.push(12);
            out.extend_from_slice(bytes);
        }
        Record::Set { key, value } => {
            out.push(14);
            put_text(out, key);
            put_text(out, value);
        }
        Record::Offer { device, formats } => sharing::put_offer(out, *device, formats),
        Record::Timelines => out.push(16),
        Record::Cover => out.push(23),
        Record::Rules => out.push(25),
        Record::Proxy { number } => {
            out.push(24);
            put64(out, *number);
        }
        Record::Reopen(session) => {
            out.push(26);
            put_text(out, session);
        }
        Record::Started { number, start } => {
            out.push(27);
            put64(out, *number);
            put32(out, *start);
        }
        Record::Blurs(can) => {
            out.push(18);
            put32(out, u32::from(*can));
        }
        Record::Answer(answer) => sharing::put_answer(out, *answer),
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
                2 => Trust::Portal,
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
        20 => monitors::event_of(body)?,
        21 => monitors::plug(body)?,
        28 => monitors::modes(body)?,
        22 => Record::Unplug(body.u32()?),
        7 => Record::Frame,
        13 => Record::Ready {
            number: body.u64()?,
            surface: body.u32()?,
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
        15 => sharing::offer(body)?,
        19 => drag::drag(body)?,
        16 => Record::Timelines,
        23 => Record::Cover,
        25 => Record::Rules,
        24 => Record::Proxy {
            number: body.u64()?,
        },
        26 => Record::Reopen(text_of(body, crate::reopen::MOST_TEXT)?),
        27 => Record::Started {
            number: body.u64()?,
            start: body.u32()?,
        },
        18 => Record::Blurs(body.flag()?),
        17 => Record::Answer(sharing::answer(body)?),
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
    text_of(body, MOST_BYTES)
}

fn text_of(body: &mut Bytes<'_>, most: usize) -> Option<String> {
    let length = body.u32()? as usize;
    let bytes = body.take(length).filter(|b| b.len() <= most)?;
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

#[cfg(test)]
mod tests;
