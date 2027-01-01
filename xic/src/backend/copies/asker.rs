//! The program that shows the copies, at the other end of the socket: what it
//! asks, a line each, and what it is told, a line each too and the bytes that
//! line counts after it. `desk/src/copies.rs` is its side of this.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use super::store::{Copy, Form, Kind};
use crate::config::COPY_BYTES;
use crate::copying::Rules;

/// Longer than any line that asks something.
const LINE: usize = 128;
/// How much of a text is told with it; the whole only who asks for it gets.
const BEGINNING: usize = 4096;
/// What an asker may leave unread before it is given up.
const UNREAD: usize = 256 << 20;
/// What can be put on the clipboard from there.
const PUT: [&str; 2] = ["image/png", "text/plain;charset=utf-8"];

#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// Every copy there is, and each from now on.
    Follow,
    /// All of one.
    Whole(u64),
    /// Put one on the clipboard again.
    Take(u64),
    Forget(u64),
    Clear,
    /// Copy this.
    Put(Form),
}

/// What is not understood ends the connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Unknown;

/// What the line asks, or how many bytes of which kind belong to it.
enum Line {
    Done(Ask),
    Bytes(&'static str, usize),
}

fn line(text: &str) -> Option<Line> {
    let words: Vec<&str> = text.split(' ').collect();
    Some(Line::Done(match words[..] {
        ["follow"] => Ask::Follow,
        ["clear"] => Ask::Clear,
        ["whole", id] => Ask::Whole(id.parse().ok()?),
        ["take", id] => Ask::Take(id.parse().ok()?),
        ["forget", id] => Ask::Forget(id.parse().ok()?),
        ["put", kind, bytes] => {
            let kind = PUT.into_iter().find(|k| *k == kind)?;
            let bytes = bytes.parse().ok().filter(|&b| b <= COPY_BYTES)?;
            return Some(Line::Bytes(kind, bytes));
        }
        _ => return None,
    }))
}

/// Takes the next question off what was said, once all of it is there.
fn next(said: &mut Vec<u8>) -> Result<Option<Ask>, Unknown> {
    let Some(end) = said.iter().take(LINE).position(|&b| b == b'\n') else {
        return if said.len() < LINE {
            Ok(None)
        } else {
            Err(Unknown)
        };
    };
    let text = std::str::from_utf8(&said[..end]).map_err(|_| Unknown)?;
    match line(text).ok_or(Unknown)? {
        Line::Done(ask) => {
            said.drain(..=end);
            Ok(Some(ask))
        }
        Line::Bytes(kind, bytes) => {
            let all = end + 1 + bytes;
            if said.len() < all {
                return Ok(None);
            }
            let rest = said.split_off(all);
            let mut put = std::mem::replace(said, rest);
            put.drain(..=end);
            Ok(Some(Ask::Put(Form {
                kind: kind.to_owned(),
                bytes: Arc::new(put),
            })))
        }
    }
}

/// What is told of a copy without its whole.
pub fn told(copy: &Copy) -> Vec<u8> {
    let (w, h) = copy.pixels();
    let (kind, beginning) = match copy.kind {
        Kind::Text => ("text", beginning(copy.whole())),
        Kind::Files => ("files", beginning(copy.whole())),
        Kind::Picture => ("picture", &[][..]),
    };
    let (id, when, all) = (copy.id, copy.when, copy.whole().len());
    let begins = beginning.len();
    let line = format!("copy {id} {kind} {when} {all} {w} {h} {begins}\n");
    [line.as_bytes(), beginning].concat()
}

/// What is kept at most, and for how long.
pub fn says_rules(rules: Rules) -> Vec<u8> {
    format!("rules {} {}\n", rules.most, rules.seconds).into_bytes()
}

/// As much as is told at once, and no letter in two.
fn beginning(text: &[u8]) -> &[u8] {
    if text.len() <= BEGINNING {
        return text;
    }
    let inside = |at: &usize| text[*at] & 0xc0 == 0x80;
    let end = (0..=BEGINNING).rev().find(|at| !inside(at)).unwrap_or(0);
    &text[..end]
}

pub struct Asker {
    stream: UnixStream,
    said: Vec<u8>,
    unread: VecDeque<Arc<Vec<u8>>>,
    /// How much of the first of these is written.
    written: usize,
    /// It wants to hear of every change.
    pub follows: bool,
}

impl Asker {
    pub fn new(stream: UnixStream) -> Self {
        Asker {
            stream,
            said: Vec::new(),
            unread: VecDeque::new(),
            written: 0,
            follows: false,
        }
    }

    /// Takes in what it says; what it asks is then in `asks`. An error ends
    /// it, as does its going away.
    pub fn listen(&mut self, asks: &mut Vec<Ask>) -> io::Result<()> {
        let mut part = [0; 1 << 16];
        loop {
            match self.stream.read(&mut part) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(some) => self.said.extend_from_slice(&part[..some]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
            let unknown = |_| io::Error::other("asked something unknown");
            while let Some(ask) = next(&mut self.said).map_err(unknown)? {
                asks.push(ask);
            }
        }
    }

    pub fn tell(&mut self, bytes: impl Into<Arc<Vec<u8>>>) {
        self.unread.push_back(bytes.into());
    }

    pub fn is_behind(&self) -> bool {
        !self.unread.is_empty()
    }

    /// Writes what there is room for; an error ends it.
    pub fn go_on(&mut self) -> io::Result<()> {
        while let Some(first) = self.unread.front() {
            let left = &first[self.written..];
            if left.is_empty() {
                self.unread.pop_front();
                self.written = 0;
                continue;
            }
            match self.stream.write(left) {
                Ok(some) => self.written += some,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        match self.unread.iter().map(|u| u.len()).sum::<usize>() {
            0..=UNREAD => Ok(()),
            _ => Err(io::Error::other("it reads nothing")),
        }
    }
}

impl AsFd for Asker {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

#[cfg(test)]
mod tests;
