//! Runs a recording again, headless: the same inputs in the same order give
//! the same state and the same answers to clients.

use std::fmt::Write;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use wire::conn::Conn;

use super::format::MOST_FD_SIZE;
use super::{Error, Record, parse};
use crate::backend::drm_node::DrmNode;
use crate::backend::fence::{Fake, Timelines};
use crate::backend::shm;
use crate::event_loop::{EventLoop, Input};
use crate::server::Board;
use crate::server::{ClientId, Settings, Trust};

/// A replayed connection: our end of its socket, and what it was sent.
struct Peer {
    number: u64,
    id: ClientId,
    socket: UnixStream,
    sent: usize,
    /// FNV-1a over everything sent.
    hash: u64,
}

impl Peer {
    /// Reads what the server has sent, so that it never has to wait.
    fn drain(&mut self) -> io::Result<()> {
        let mut buffer = [0; 4096];
        loop {
            match self.socket.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(length) => {
                    self.sent += length;
                    self.hash = buffer[..length].iter().fold(self.hash, |hash, &byte| {
                        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }
}

/// Empty memory standing in for a client's descriptors. Whatever size it had
/// when sent, it is made as large as a descriptor can be recorded as, because
/// the client may have grown it later; being sparse, that costs nothing. The
/// server keeps and closes it as it did the original.
fn stand_ins(count: usize) -> io::Result<Vec<OwnedFd>> {
    (0..count).map(|_| shm::anonymous(MOST_FD_SIZE)).collect()
}

fn of(board: u8) -> Board {
    match board {
        0 => Board::Clipboard,
        _ => Board::Primary,
    }
}

/// The state a recording led to.
pub struct Replayed {
    pub server: EventLoop,
    /// How many records were run.
    pub steps: usize,
    peers: Vec<Peer>,
}

impl Replayed {
    /// `xic dump` of the end state, and what every client was sent.
    pub fn dump(&self) -> String {
        let mut text = format!("after {} records\n", self.steps);
        text += &self.server.dump();
        for peer in &self.peers {
            // Writing to a String cannot fail.
            let _ = writeln!(
                text,
                "client {} was sent {} bytes, hash {:016x}",
                peer.number, peer.sent, peer.hash
            );
        }
        text
    }

    fn peer(&mut self, number: u64) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.number == number)
    }

    fn connect(&mut self, number: u64, trust: Trust, cap: usize) -> io::Result<()> {
        let (socket, theirs) = UnixStream::pair()?;
        socket.set_nonblocking(true)?;
        let conn = Conn::new(theirs, cap)?;
        let added = self.server.input(Input::Connected(Box::new(conn), trust));
        let id = added.ok_or_else(|| io::Error::other("the client was not added"))?;
        self.peers.push(Peer {
            number,
            id,
            socket,
            sent: 0,
            hash: 0xcbf2_9ce4_8422_2325,
        });
        Ok(())
    }

    fn step(&mut self, record: Record<'_>, at: usize, cap: usize) -> io::Result<()> {
        let damaged = || io::Error::other(Error::Corrupt(at));
        let input = match record {
            Record::Connect { number, trust } => {
                // Numbers count up, which is also what names them.
                let next = self.peers.last().map_or(1, |p| p.number.saturating_add(1));
                if number != next {
                    return Err(damaged());
                }
                return self.connect(number, trust, cap);
            }
            Record::Read { number, bytes, fds } => {
                let id = self.peer(number).ok_or_else(damaged)?.id;
                Input::Bytes(id, bytes.to_vec(), stand_ins(fds.len())?)
            }
            Record::Gone { number } => Input::Gone(self.peer(number).ok_or_else(damaged)?.id),
            Record::Frame => Input::Frame,
            Record::Cover => Input::Cover,
            Record::Rules => Input::Rules,
            Record::Proxy { number } => Input::Proxy(self.peer(number).ok_or_else(damaged)?.id),
            Record::Ready { number, surface } => {
                Input::Ready(self.peer(number).ok_or_else(damaged)?.id, surface)
            }
            Record::Reopen(session) => Input::Reopen(session),
            Record::Started { number, start } => {
                Input::Started(self.peer(number).ok_or_else(damaged)?.id, start)
            }
            Record::Shown {
                number,
                surface,
                shown,
            } => Input::Shown {
                client: self.peer(number).ok_or_else(damaged)?.id,
                surface,
                shown,
            },
            Record::Clock(now) => Input::Clock(now),
            Record::Due => Input::Due,
            Record::Event(event) => Input::Backend(event),
            Record::Monitor { monitor, event } => Input::Monitor(monitor, event),
            Record::Plug(plug) => Input::Plug(plug),
            Record::Modes { monitor, modes } => Input::Modes(monitor, modes),
            Record::Unplug(number) => Input::Unplug(number),
            Record::HostSelection { board, types } => Input::HostSelection(of(board), types),
            Record::HostWants { board, kind } => {
                Input::HostWants(of(board), kind, shm::anonymous(0)?)
            }
            Record::HostDrag(said) => Input::HostDrag(said.with(|()| shm::anonymous(0))?),
            Record::Entropy(bytes) => Input::Entropy(bytes),
            Record::Set { key, value } => Input::Set { key, value },
            Record::Blurs(can) => Input::RendererBlurs(can),
            Record::Offer { device, formats } => {
                let node = DrmNode::from_device(device);
                self.server.offer_dmabuf(node, formats);
                return Ok(());
            }
            // Any file stands for a timeline of these.
            Record::Timelines => {
                self.server.use_timelines(Timelines::Fake(Fake::default()));
                return Ok(());
            }
            // Handed to the server with the record they answer.
            Record::Answer(_) => return Ok(()),
            Record::Keymap(size) => {
                let keymap = shm::anonymous(u64::from(size))?;
                Input::Keymap(keymap, size)
            }
        };
        self.server.input(input);
        Ok(())
    }
}

/// Replays a recording, or only its first `until` records. `settings` must
/// offer the globals the recorded session offered.
pub fn replay(file: &[u8], mut settings: Settings, until: Option<usize>) -> io::Result<Replayed> {
    let (header, records) = parse(file).map_err(io::Error::other)?;
    // Our ends are drained after every step; nobody can fall behind.
    settings.outgoing_cap = settings.outgoing_cap.max(1 << 24);
    let cap = settings.outgoing_cap;
    let mut replayed = Replayed {
        server: EventLoop::headless_with(settings, header.options),
        steps: 0,
        peers: Vec::new(),
    };
    replayed.server.answer_from_a_recording()?;
    let wanted = until.unwrap_or(usize::MAX);
    let mut records = records.into_iter().peekable();
    let mut at = 0;
    while let Some(record) = records.next_if(|_| at < wanted) {
        at += 1;
        // What was asked while it was run follows it.
        let mut answers = Vec::new();
        while let Some(Record::Answer(answer)) = records.next_if(|r| matches!(r, Record::Answer(_)))
        {
            answers.push(answer);
        }
        let skipped = answers.len();
        replayed.server.give_answers(answers);
        replayed.step(record, at, cap)?;
        replayed.server.settle_output();
        replayed.peers.iter_mut().try_for_each(Peer::drain)?;
        // Its answers were run with it.
        at += skipped;
        replayed.steps = at;
    }
    Ok(replayed)
}
