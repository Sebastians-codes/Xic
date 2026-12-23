//! The socket to PipeWire's server: whole messages with the descriptors that
//! came with them in, and ours out, waiting for room without blocking.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;

use pipewire::message;

use crate::backend::dbus::{receive, send};

/// The most descriptors kept for messages not yet whole.
const MOST_WAITING: usize = 256;

#[derive(Debug)]
pub struct Link {
    socket: UnixStream,
    inbound: Vec<u8>,
    arrived: VecDeque<OwnedFd>,
    /// Each with the descriptors that go with its first byte.
    outbound: VecDeque<(Vec<u8>, Vec<OwnedFd>)>,
}

fn broken(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("PipeWire: {what}"))
}

impl Link {
    pub fn new(socket: UnixStream) -> io::Result<Self> {
        socket.set_nonblocking(true)?;
        Ok(Link {
            socket,
            inbound: Vec::new(),
            arrived: VecDeque::new(),
            outbound: VecDeque::new(),
        })
    }

    /// Queues `bytes`, `descriptors` going with them, and sends what there
    /// is room for.
    pub fn say(&mut self, bytes: Vec<u8>, descriptors: Vec<OwnedFd>) -> io::Result<()> {
        if !bytes.is_empty() {
            self.outbound.push_back((bytes, descriptors));
        }
        self.flush()
    }

    pub fn flush(&mut self) -> io::Result<()> {
        while let Some((bytes, descriptors)) = self.outbound.front_mut() {
            let raw: Vec<RawFd> = descriptors.iter().map(|fd| fd.as_raw_fd()).collect();
            match send(self.socket.as_fd(), bytes, &raw) {
                Ok(sent) => {
                    descriptors.clear();
                    bytes.drain(..sent);
                    if bytes.is_empty() {
                        self.outbound.pop_front();
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Whether something waits for room.
    pub fn unsent(&self) -> bool {
        !self.outbound.is_empty()
    }

    /// Reads all that has arrived.
    pub fn read(&mut self) -> io::Result<()> {
        let mut room = [0; 16 * 1024];
        loop {
            match receive(self.socket.as_fd(), &mut room, &mut self.arrived) {
                Ok(0) => return Err(broken("it hung up")),
                Ok(_) if self.arrived.len() > MOST_WAITING => {
                    return Err(broken("too many descriptors"));
                }
                Ok(count) => self.inbound.extend_from_slice(&room[..count]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The next whole message read, and its descriptors.
    pub fn next(&mut self) -> io::Result<Option<(Vec<u8>, Vec<OwnedFd>)>> {
        let Some(length) = message::length(&self.inbound).map_err(broken)? else {
            return Ok(None);
        };
        if self.inbound.len() < length {
            return Ok(None);
        }
        let bytes: Vec<u8> = self.inbound.drain(..length).collect();
        let count = message::parse(&bytes).map_err(broken)?.descriptors;
        if count > self.arrived.len() {
            return Err(broken("a message without its descriptors"));
        }
        Ok(Some((bytes, self.arrived.drain(..count).collect())))
    }
}

impl AsFd for Link {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::backend::shm;

    fn message(value: i32, descriptors: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut speaker = message::Speaker::default();
        speaker.say(&mut bytes, (0, 1), descriptors, |w| w.int(value));
        bytes
    }

    #[test]
    fn messages_keep_their_descriptors_however_they_arrive() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (mut ours, mut theirs) = (Link::new(ours).unwrap(), Link::new(theirs).unwrap());
        let file = |bytes| shm::anonymous(bytes).unwrap();
        ours.say(message(1, 0), Vec::new()).unwrap();
        ours.say(message(2, 2), vec![file(10), file(20)]).unwrap();
        ours.say(message(3, 1), vec![file(30)]).unwrap();
        theirs.read().unwrap();
        let mut lengths = Vec::new();
        while let Some((_, descriptors)) = theirs.next().unwrap() {
            let of = |fd: &OwnedFd| shm::length(fd.as_fd()).unwrap();
            lengths.push(descriptors.iter().map(of).collect::<Vec<_>>());
        }
        assert_eq!(lengths, [vec![], vec![10, 20], vec![30]]);
    }

    #[test]
    fn half_a_message_waits_for_the_rest() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let mut theirs = Link::new(theirs).unwrap();
        let bytes = message(1, 0);
        ours.write_all(&bytes[..20]).unwrap();
        theirs.read().unwrap();
        assert!(theirs.next().unwrap().is_none());
        ours.write_all(&bytes[20..]).unwrap();
        theirs.read().unwrap();
        assert_eq!(theirs.next().unwrap().unwrap().0, bytes);
    }

    #[test]
    fn rejects_a_message_whose_descriptors_never_came() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let mut theirs = Link::new(theirs).unwrap();
        ours.write_all(&message(1, 1)).unwrap();
        theirs.read().unwrap();
        assert!(theirs.next().is_err());
    }

    #[test]
    fn a_server_that_hangs_up_is_an_error() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let mut theirs = Link::new(theirs).unwrap();
        // A program another test is starting holds a copy until its exec.
        let _copy = ours.try_clone().unwrap();
        // Not `drop`, which leaves the copy to hold the connection open.
        ours.shutdown(std::net::Shutdown::Both).unwrap();
        assert!(theirs.read().is_err());
    }
}
