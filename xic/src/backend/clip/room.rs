//! How much a recording may still take of the disk, and when the user is to
//! hear that it is little.

use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;

use super::tell;
use crate::backend::child::Child;

/// Left free on the disk, for the rest of the system and the file's end.
const SPARE: u64 = 1 << 30;
/// With no more minutes of recording to go than these, the user is told: once
/// for each.
const SOON: [u64; 2] = [10, 2];

/// Bytes free on the disk `file` is on.
#[allow(unsafe_code)]
pub fn free(file: &File) -> io::Result<u64> {
    // SAFETY: a struct of plain numbers, for which all zeroes is a value.
    let mut told: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: an open descriptor of ours and a struct of the right type, which
    // outlives the call.
    match unsafe { libc::fstatvfs(file.as_raw_fd(), &raw mut told) } {
        0 => Ok(told.f_bavail * told.f_frsize),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Fails once no more is to be written.
pub fn there_is(free: u64) -> io::Result<()> {
    match free < SPARE {
        true => Err(io::Error::other("the disk is nearly full")),
        false => Ok(()),
    }
}

/// What the user was told of it.
#[derive(Debug, Default)]
pub struct Told(usize);

impl Told {
    /// With `free` bytes, and `bits` recorded a second: how many minutes are
    /// left, if that is news to the user.
    pub fn news(&mut self, free: u64, bits: u64) -> Option<u64> {
        let minutes = free.saturating_sub(SPARE) / (bits / 8 * 60).max(1);
        let reached = SOON.iter().filter(|&&soon| minutes < soon).count();
        let news = reached > self.0;
        self.0 = self.0.max(reached);
        news.then_some(minutes)
    }

    /// Tells the user what is news to them.
    pub fn look(&mut self, free: u64, bits: u64, told: &mut Vec<Child>) {
        if let Some(minutes) = self.news(free, bits) {
            tell(told, "The disk is nearly full", &said(minutes));
        }
    }
}

/// How that is said.
fn said(minutes: u64) -> String {
    match minutes {
        0 => "Room for less than a minute more".to_owned(),
        1 => "Room for about a minute more".to_owned(),
        _ => format!("Room for about {minutes} minutes more"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minute of 60 megabits a second.
    const MINUTE: u64 = 450_000_000;
    const BITS: u64 = 60_000_000;

    #[test]
    fn accepts_a_disk_with_room_and_says_nothing() {
        let mut told = Told::default();
        for minutes in [10, 60, 10_000] {
            assert_eq!(told.news(SPARE + minutes * MINUTE, BITS), None);
        }
        assert!(there_is(SPARE).is_ok());
    }

    #[test]
    fn rejects_a_full_one_and_tells_of_it_before_and_once_for_each_step() {
        let mut told = Told::default();
        let mut said = Vec::new();
        for left in (0..=MINUTE * 12).rev().step_by(MINUTE as usize / 60) {
            said.extend(told.news(SPARE + left, BITS));
        }
        assert_eq!(said, [9, 1]);
        assert!(there_is(SPARE - 1).is_err());
        // One that begins there hears of it at once, and no more after.
        let mut told = Told::default();
        assert_eq!(told.news(SPARE + MINUTE / 2, BITS), Some(0));
        assert_eq!(told.news(0, BITS), None);
    }

    #[test]
    fn a_disk_that_is_emptied_and_fills_again_is_told_of_once() {
        let mut told = Told::default();
        assert_eq!(told.news(SPARE + 5 * MINUTE, BITS), Some(5));
        assert_eq!(told.news(SPARE + 50 * MINUTE, BITS), None);
        assert_eq!(told.news(SPARE + 5 * MINUTE, BITS), None);
    }
}
