//! Small programs that ask the user something and print the answer.

use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use crate::backend::child::Child;

/// The most of an answer that is read.
pub const LONGEST: u64 = 256;

/// Runs `argv`; what it prints comes through the socket.
pub fn ask(argv: &[&str]) -> io::Result<(Child, UnixStream)> {
    let (ours, theirs) = UnixStream::pair()?;
    let [program, arguments @ ..] = argv else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    command.stdout(Stdio::from(OwnedFd::from(theirs)));
    Ok((Child::spawn(command)?, ours))
}

/// What a program that ended has printed, up to `most` bytes.
pub fn answer(mut from: UnixStream, most: u64) -> io::Result<Vec<u8>> {
    // It has ended, but what it started may still hold the other end.
    from.set_nonblocking(true)?;
    let mut said = Vec::new();
    match (&mut from).take(most).read_to_end(&mut said) {
        Err(e) if e.kind() != io::ErrorKind::WouldBlock => Err(e),
        _ => Ok(said),
    }
}
