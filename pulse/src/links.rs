//! How much each connection of this machine has carried, as the kernel tells of its sockets
//! (sock_diag(7)). Only TCP is counted there: what goes by UDP can't be told.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use rustix::fd::OwnedFd;
use rustix::net::netlink::{SOCK_DIAG, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType};
use rustix::net::{recv, sendto, socket_with};

use crate::read::vitals::Flow;

/// One connection, by the number a process's open files name it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carried {
    pub inode: u64,
    pub flow: Flow,
    pub peer: IpAddr,
}

/// What is asked and answered (linux/netlink.h, linux/inet_diag.h).
const BY_FAMILY: u16 = 20;
const ERROR: u16 = 2;
const DONE: u16 = 3;
const ASK_FOR_ALL: u16 = 0x301;
const TCP: u8 = 6;
/// The piece of an answer that has the counts, and the bit that asks for it.
const INFO: u16 = 2;
/// Every state but one that waits for a connection, and one that is only kept for late packets.
const STATES: u32 = !(1 << 10 | 1 << 6);
const HEADER: usize = 16;
/// An answer without its pieces, and where things are in it.
const ANSWER: usize = 72;
const PEER: usize = 24;
const INODE: usize = 68;
/// Where the counts are in that piece.
const ACKED: usize = 120;
const RECEIVED: usize = 128;

fn question(family: u8) -> Vec<u8> {
    let mut all = Vec::with_capacity(72);
    all.extend(72u32.to_ne_bytes());
    all.extend(BY_FAMILY.to_ne_bytes());
    all.extend(ASK_FOR_ALL.to_ne_bytes());
    all.extend([0; 8]);
    all.extend([family, TCP, 1 << (INFO - 1), 0]);
    all.extend(STATES.to_ne_bytes());
    all.extend([0; 48]);
    all
}

/// The socket that is asked, kept open from one look to the next.
pub struct Links {
    socket: Option<OwnedFd>,
    buffer: Vec<u8>,
}

impl Default for Links {
    fn default() -> Self {
        Self { socket: None, buffer: vec![0; 1 << 16] }
    }
}

impl Links {
    /// All there are. Where the kernel does not tell there are none.
    pub fn all(&mut self) -> Vec<Carried> {
        let mut all = Vec::new();
        for family in [AddressFamily::INET, AddressFamily::INET6] {
            if self.ask(family, &mut all).is_err() {
                // what is left in it would be taken for the next answer
                self.socket = None;
            }
        }
        all
    }

    fn ask(&mut self, family: AddressFamily, all: &mut Vec<Carried>) -> io::Result<()> {
        let socket = match &self.socket {
            Some(socket) => socket,
            None => {
                let kind = SocketType::DGRAM;
                let flags = SocketFlags::CLOEXEC;
                let new = socket_with(AddressFamily::NETLINK, kind, flags, Some(SOCK_DIAG))?;
                self.socket.insert(new)
            }
        };
        let to = SocketAddrNetlink::new(0, 0);
        sendto(socket, &question(family.as_raw() as u8), SendFlags::empty(), &to)?;
        loop {
            // the answer is there by now: it is never waited for
            let (long, _) = recv(socket, &mut self.buffer[..], RecvFlags::DONTWAIT)?;
            if long == 0 || answers(&self.buffer[..long], all) {
                return Ok(());
            }
        }
    }
}

fn number<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at + N)?.try_into().ok()
}

/// Takes in some answers. Says whether these were the last ones.
fn answers(mut bytes: &[u8], all: &mut Vec<Carried>) -> bool {
    while let (Some(long), Some(kind)) = (number(bytes, 0), number(bytes, 4)) {
        let long = u32::from_ne_bytes(long) as usize;
        let Some(answer) = bytes.get(HEADER..long) else { return true };
        match u16::from_ne_bytes(kind) {
            ERROR | DONE => return true,
            BY_FAMILY => all.extend(carried(answer)),
            _ => {}
        }
        bytes = bytes.get(long.next_multiple_of(4)..).unwrap_or_default();
    }
    false
}

fn carried(answer: &[u8]) -> Option<Carried> {
    let peer = match AddressFamily::from_raw(u16::from(*answer.first()?)) {
        AddressFamily::INET => IpAddr::V4(Ipv4Addr::from(number::<4>(answer, PEER)?)),
        _ => IpAddr::V6(Ipv6Addr::from(number::<16>(answer, PEER)?)).to_canonical(),
    };
    let inode = u64::from(u32::from_ne_bytes(number(answer, INODE)?));
    let mut pieces = answer.get(ANSWER..)?;
    while let (Some(long), Some(kind)) = (number(pieces, 0), number(pieces, 2)) {
        let long = usize::from(u16::from_ne_bytes(long));
        let piece = pieces.get(4..long)?;
        if u16::from_ne_bytes(kind) == INFO {
            let count = |at: usize| number(piece, at).map(u64::from_ne_bytes);
            let flow = Flow { into: count(RECEIVED)?, out: count(ACKED)? };
            return Some(Carried { inode, flow, peer });
        }
        pieces = pieces.get(long.next_multiple_of(4)..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(inode: u32, [into, out]: [u64; 2]) -> Vec<u8> {
        let mut body = vec![0; ANSWER];
        body[0] = AddressFamily::INET.as_raw() as u8;
        body[PEER..PEER + 4].copy_from_slice(&[1, 2, 3, 4]);
        body[INODE..].copy_from_slice(&inode.to_ne_bytes());
        // a piece nobody asked for, of a length that is none of four
        body.extend([[5, 0], [9, 0], [7, 0], [0, 0]].concat());
        let mut info = vec![0; 200];
        info[RECEIVED..RECEIVED + 8].copy_from_slice(&into.to_ne_bytes());
        info[ACKED..ACKED + 8].copy_from_slice(&out.to_ne_bytes());
        body.extend(204u16.to_ne_bytes());
        body.extend(INFO.to_ne_bytes());
        body.extend(info);
        message(BY_FAMILY, &body)
    }

    fn message(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut all = ((HEADER + body.len()) as u32).to_ne_bytes().to_vec();
        all.extend(kind.to_ne_bytes());
        all.extend([0; 10]);
        all.extend(body);
        all
    }

    #[test]
    fn each_connection_says_how_much_it_carried() {
        let mut all = Vec::new();
        let bytes = [answer(77, [5000, 300]), answer(78, [1, 2])].concat();
        assert!(!answers(&bytes, &mut all), "more may come");
        let peer = IpAddr::from([1, 2, 3, 4]);
        assert_eq!(all[0], Carried { inode: 77, flow: Flow { into: 5000, out: 300 }, peer });
        assert_eq!((all.len(), all[1].inode), (2, 78));
        assert!(answers(&message(DONE, &[0; 4]), &mut all));
        // what is cut off is no answer
        assert!(answers(&bytes[..100], &mut all));
        assert_eq!(all.len(), 2);
    }
}
