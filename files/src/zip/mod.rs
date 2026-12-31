//! What is in a zip file, read without unpacking it: books, office documents and comics are zips.
//!
//! Nothing a zip says of itself is believed. What comes out is counted as it comes and stops at
//! the [`Limits`], and a name is only what an entry is called, never a path on the disk.
//! [`crate::ops`] lists and extracts archives of any kind.

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering};

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

#[cfg(test)]
pub mod tests;

/// How much there may be in a zip, and how much is unpacked of it.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub entries: usize,
    /// Bytes unpacked of one entry.
    pub each: usize,
    /// Bytes unpacked of all of them, for as long as the zip is open.
    pub total: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { entries: 100_000, each: 64 << 20, total: 1 << 30 }
    }
}

/// Why something can't be read, to be shown to a person.
#[derive(Debug)]
pub enum Wrong {
    NoZip,
    Damaged,
    Locked,
    TooLarge,
    /// Packed in one of the ways hardly anything uses.
    Packing(u16),
    Disk(io::Error),
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Wrong::NoZip => f.write_str("It isn't a zip file, or its end is missing"),
            Wrong::Damaged => f.write_str("It is damaged"),
            Wrong::Locked => f.write_str("It is locked with a password"),
            Wrong::TooLarge => f.write_str("There is too much in it"),
            Wrong::Packing(way) => write!(f, "It is packed in a way not known here ({way})"),
            Wrong::Disk(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Wrong {}

/// Something that ends too early is damaged; everything else is the disk's doing.
impl From<io::Error> for Wrong {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::UnexpectedEof => Wrong::Damaged,
            _ => Wrong::Disk(error),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    /// With `/` between folders; what isn't UTF-8 in it is replaced.
    pub name: String,
    /// The bytes it is said to have.
    pub len: u64,
    packed: u64,
    /// Where its own header is.
    at: u64,
    sum: u32,
    way: u16,
    locked: bool,
}

pub struct Zip {
    file: File,
    /// The bytes of the file.
    whole: u64,
    entries: Vec<Entry>,
    /// By name, and by name in small letters: books are written on systems that see no
    /// difference.
    names: HashMap<String, usize>,
    each: usize,
    left: AtomicU64,
}

const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// The end of a zip without its remark, and the longest that remark can be.
const END: usize = 22;
const REMARK: usize = 0xffff;
/// The part before it that says where the larger numbers of a zip64 are.
const LOCATOR: usize = 20;
const END64: usize = 56;
const LISTED: usize = 46;
const HEADER: usize = 30;
/// More than a hundred thousand names need.
const LIST: u64 = 64 << 20;

const PIECE: usize = 128 << 10;

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    bytes[at..].first_chunk().map_or(0, |b| u16::from_le_bytes(*b))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes[at..].first_chunk().map_or(0, |b| u32::from_le_bytes(*b))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    bytes[at..].first_chunk().map_or(0, |b| u64::from_le_bytes(*b))
}

/// Where the list of the entries is.
struct List {
    whole: u64,
    at: u64,
    len: u64,
    entries: u64,
    /// The bytes before the zip's own beginning: a program that unpacks itself has some.
    before: u64,
}

fn list(file: &File) -> Result<List, Wrong> {
    let whole = file.metadata()?.len();
    let from = whole.saturating_sub((END + REMARK + LOCATOR) as u64);
    let mut tail = vec![0; (whole - from) as usize];
    file.read_exact_at(&mut tail, from)?;
    let is_end = |&at: &usize| {
        tail[at..].starts_with(b"PK\x05\x06")
            // a remark may hold the same letters
            && at + END + usize::from(u16_at(&tail, at + 20)) <= tail.len()
    };
    let at = (0..(tail.len() + 1).saturating_sub(END)).rev().find(is_end).ok_or(Wrong::NoZip)?;
    let end = &tail[at..];
    let mut entries = u64::from(u16_at(end, 10));
    let mut len = u64::from(u32_at(end, 12));
    let mut start = u64::from(u32_at(end, 16));
    let mut behind = from + at as u64;
    if entries == 0xffff || len == 0xffff_ffff || start == 0xffff_ffff {
        let locator = at.checked_sub(LOCATOR).map(|at| &tail[at..]);
        if let Some(locator) = locator.filter(|bytes| bytes.starts_with(b"PK\x06\x07")) {
            let mut end = [0; END64];
            let said = u64_at(locator, 8);
            // right before the locator, also where the zip begins later than it says
            let near = (behind - LOCATOR as u64).saturating_sub(END64 as u64);
            let found = [said, near].into_iter().find(|&at| {
                file.read_exact_at(&mut end, at).is_ok() && end.starts_with(b"PK\x06\x06")
            });
            behind = found.ok_or(Wrong::Damaged)?;
            (entries, len, start) = (u64_at(&end, 32), u64_at(&end, 40), u64_at(&end, 48));
        }
    }
    let at = behind.checked_sub(len).ok_or(Wrong::Damaged)?;
    let before = at.checked_sub(start).ok_or(Wrong::Damaged)?;
    Ok(List { whole, at, len, entries, before })
}

impl Zip {
    pub fn open(file: File, limits: Limits) -> Result<Self, Wrong> {
        let List { whole, at, len, entries: count, before } = list(&file)?;
        if count > limits.entries as u64 || len > LIST {
            return Err(Wrong::TooLarge);
        }
        let mut bytes = vec![0; len as usize];
        file.read_exact_at(&mut bytes, at)?;
        let mut entries = Vec::with_capacity(count as usize);
        let mut rest = &bytes[..];
        while rest.len() >= LISTED && rest.starts_with(b"PK\x01\x02") {
            if entries.len() == limits.entries {
                return Err(Wrong::TooLarge);
            }
            let (head, after) = rest.split_at(LISTED);
            let [name, extra, remark] = [28, 30, 32].map(|at| usize::from(u16_at(head, at)));
            let end = name + extra;
            let (Some(words), Some(next)) = (after.get(..end), after.get(end + remark..)) else {
                return Err(Wrong::Damaged);
            };
            rest = next;
            let (name, extra) = words.split_at(name);
            let mut entry = Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                len: u32_at(head, 24).into(),
                packed: u32_at(head, 20).into(),
                at: u32_at(head, 42).into(),
                sum: u32_at(head, 16),
                way: u16_at(head, 10),
                locked: u16_at(head, 8) & 1 != 0,
            };
            enlarge(&mut entry, extra);
            entry.at = entry.at.saturating_add(before);
            entries.push(entry);
        }
        if (entries.len() as u64) < count {
            return Err(Wrong::Damaged);
        }
        let named = entries.iter().enumerate().map(|(at, entry): (_, &Entry)| (&entry.name, at));
        let mut names: HashMap<_, _> = named.map(|(name, at)| (name.clone(), at)).collect();
        for (at, entry) in entries.iter().enumerate() {
            names.entry(entry.name.to_lowercase()).or_insert(at);
        }
        Ok(Self { file, whole, entries, names, each: limits.each, left: limits.total.into() })
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry of this name, whether in small letters or large ones.
    pub fn find(&self, name: &str) -> Option<&Entry> {
        let at = self.names.get(name).or_else(|| self.names.get(&name.to_lowercase()));
        at.map(|&at| &self.entries[at])
    }

    /// All of an entry, if it is what the zip says it is. Several can be read at once.
    pub fn read(&self, entry: &Entry) -> Result<Vec<u8>, Wrong> {
        if entry.len > self.each as u64 {
            return Err(Wrong::TooLarge);
        }
        let (bytes, is_all) = self.unpack(entry, self.each)?;
        if !is_all {
            return Err(Wrong::TooLarge);
        }
        if bytes.len() as u64 != entry.len || sum(&bytes) != entry.sum {
            return Err(Wrong::Damaged);
        }
        Ok(bytes)
    }

    /// The first `most` bytes of an entry, or all where it has fewer. They may be damaged ones:
    /// that shows only at the end.
    pub fn start(&self, entry: &Entry, most: usize) -> Result<Vec<u8>, Wrong> {
        Ok(self.unpack(entry, most.min(self.each))?.0)
    }

    /// Counts what is unpacked; there is an end to it, however the entries are entangled.
    fn count(&self, bytes: usize) -> Result<(), Wrong> {
        let take = |left: u64| left.checked_sub(bytes as u64);
        let taken = self.left.try_update(Ordering::Relaxed, Ordering::Relaxed, take);
        taken.map(drop).map_err(|_| Wrong::TooLarge)
    }

    /// At most `most` bytes, and whether they are all there are.
    fn unpack(&self, entry: &Entry, most: usize) -> Result<(Vec<u8>, bool), Wrong> {
        if entry.locked {
            return Err(Wrong::Locked);
        }
        if entry.at > self.whole {
            return Err(Wrong::Damaged);
        }
        let mut header = [0; HEADER];
        self.file.read_exact_at(&mut header, entry.at)?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(Wrong::Damaged);
        }
        // its names may be other ones here than in the list
        let words = u64::from(u16_at(&header, 26)) + u64::from(u16_at(&header, 28));
        let from = entry.at + HEADER as u64 + words;
        match entry.way {
            STORED => {
                let long = entry.packed.min(most as u64) as usize;
                // a length that isn't true must not take the memory
                if from + long as u64 > self.whole {
                    return Err(Wrong::Damaged);
                }
                self.count(long)?;
                let mut out = vec![0; long];
                self.file.read_exact_at(&mut out, from)?;
                Ok((out, entry.packed <= most as u64))
            }
            DEFLATED => self.inflate(from, entry, most),
            way => Err(Wrong::Packing(way)),
        }
    }

    fn inflate(&self, from: u64, entry: &Entry, most: usize) -> Result<(Vec<u8>, bool), Wrong> {
        let mut unpacker = Box::<DecompressorOxide>::default();
        let mut packed = vec![0; PIECE.min(usize::try_from(entry.packed).unwrap_or(PIECE))];
        let (mut read, mut piece) = (0, 0..0);
        // as much as it is said to have, but no more at once than that many bytes can become
        let likely = entry.len.min(entry.packed.saturating_mul(1032)).min(most as u64) as usize;
        let mut out = vec![0; likely.clamp(1, 16 << 20).min(most.max(1))];
        self.count(out.len())?;
        let mut filled = 0;
        loop {
            if piece.is_empty() && read < entry.packed {
                let long = packed.len().min((entry.packed - read) as usize);
                self.file.read_exact_at(&mut packed[..long], from + read)?;
                read += long as u64;
                piece = 0..long;
            }
            let more =
                if read < entry.packed { inflate_flags::TINFL_FLAG_HAS_MORE_INPUT } else { 0 };
            let flags = more | inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
            let (status, taken, given) =
                decompress(&mut unpacker, &packed[piece.clone()], &mut out, filled, flags);
            piece.start += taken;
            filled += given;
            match status {
                TINFLStatus::Done => {
                    out.truncate(filled);
                    return Ok((out, true));
                }
                TINFLStatus::NeedsMoreInput if read < entry.packed => {}
                TINFLStatus::HasMoreOutput if out.len() >= most => {
                    out.truncate(most);
                    return Ok((out, false));
                }
                TINFLStatus::HasMoreOutput => {
                    let larger = out.len().saturating_mul(2).min(most);
                    self.count(larger - out.len())?;
                    out.resize(larger, 0);
                }
                _ => return Err(Wrong::Damaged),
            }
        }
    }
}

/// The numbers of an entry that need more than 32 bits stand apart from the others.
fn enlarge(entry: &mut Entry, mut extra: &[u8]) {
    while extra.len() >= 4 {
        let (kind, long) = (u16_at(extra, 0), usize::from(u16_at(extra, 2)));
        let Some(mut large) = extra.get(4..4 + long) else { return };
        if kind == 1 {
            for number in [&mut entry.len, &mut entry.packed, &mut entry.at] {
                if *number == 0xffff_ffff && large.len() >= 8 {
                    *number = u64_at(large, 0);
                    large = &large[8..];
                }
            }
            return;
        }
        extra = &extra[4 + long..];
    }
}

/// The checksum of a zip, eight bytes at a time.
fn sum(bytes: &[u8]) -> u32 {
    static TABLES: [[u32; 256]; 8] = tables();
    let (eights, rest) = bytes.as_chunks::<8>();
    let sum = eights.iter().fold(!0, |sum: u32, eight| {
        let eight = u64::from_le_bytes(*eight) ^ u64::from(sum);
        let byte = |n: usize| TABLES[7 - n][(eight >> (8 * n)) as usize & 0xff];
        byte(0) ^ byte(1) ^ byte(2) ^ byte(3) ^ byte(4) ^ byte(5) ^ byte(6) ^ byte(7)
    });
    !rest
        .iter()
        .fold(sum, |sum, &byte| (sum >> 8) ^ TABLES[0][((sum ^ u32::from(byte)) & 0xff) as usize])
}

const fn tables() -> [[u32; 256]; 8] {
    let mut tables = [[0; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let (mut value, mut bit) = (n as u32, 0);
        while bit < 8 {
            value = if value & 1 == 1 { 0xedb8_8320 ^ (value >> 1) } else { value >> 1 };
            bit += 1;
        }
        tables[0][n] = value;
        n += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut n = 0;
        while n < 256 {
            let before: u32 = tables[table - 1][n];
            tables[table][n] = (before >> 8) ^ tables[0][(before & 0xff) as usize];
            n += 1;
        }
        table += 1;
    }
    tables
}
