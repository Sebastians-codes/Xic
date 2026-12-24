use std::io::{Read, Seek, Write};
use std::os::fd::{AsRawFd, OwnedFd};

use super::*;
use crate::proto::{wl_display, wl_shm, wl_surface};

fn pair(cap: usize) -> (Conn, Conn) {
    let (a, b) = UnixStream::pair().unwrap();
    (Conn::new(a, cap).unwrap(), Conn::new(b, cap).unwrap())
}

/// A raw socket on one side, a `Conn` on the other.
fn raw() -> (UnixStream, Conn) {
    let (a, b) = UnixStream::pair().unwrap();
    (a, Conn::new(b, 4096).unwrap())
}

fn null_fd() -> OwnedFd {
    std::fs::File::open("/dev/null").unwrap().into()
}

fn pool(conn: &mut Conn, id: u32, fd: OwnedFd) {
    conn.send(|out| wl_shm::req::create_pool(out, 3, id, fd, 64))
        .unwrap();
}

/// Reads one `create_pool` and returns its id and descriptor.
fn take_pool(conn: &mut Conn) -> Option<(u32, OwnedFd)> {
    let mut message = conn.next_message().unwrap()?;
    match wl_shm::Request::parse(message.opcode, &mut message.args).unwrap() {
        wl_shm::Request::CreatePool { id, fd, .. } => Some((id, fd)),
        wl_shm::Request::Release => panic!("release"),
    }
}

#[test]
fn a_descriptor_arrives_with_its_message_close_on_exec() {
    let path = std::env::temp_dir().join(format!("xic-wire-fd-{}", std::process::id()));
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    file.write_all(b"shared").unwrap();
    file.rewind().unwrap();

    let (mut client, mut server) = pair(4096);
    pool(&mut client, 4, file.into());
    assert_eq!(client.flush().unwrap(), Flush::Done);
    assert_eq!(server.fill().unwrap(), Fill::Read);
    let (id, fd) = take_pool(&mut server).unwrap();
    assert_eq!(id, 4);

    let info = format!("/proc/self/fdinfo/{}", fd.as_raw_fd());
    let info = std::fs::read_to_string(info).unwrap();
    let flags = info.lines().find_map(|l| l.strip_prefix("flags:")).unwrap();
    let flags = i32::from_str_radix(flags.trim(), 8).unwrap();
    assert_ne!(flags & libc::O_CLOEXEC, 0);

    let mut text = String::new();
    std::fs::File::from(fd).read_to_string(&mut text).unwrap();
    assert_eq!(text, "shared");
}

#[test]
fn more_descriptors_than_one_send_carries_arrive_in_order() {
    let count = 3 * FDS_PER_SEND as u32 + 5;
    let (mut client, mut server) = pair(1 << 16);
    for id in 0..count {
        pool(&mut client, 10 + id, null_fd());
    }
    assert_eq!(client.flush().unwrap(), Flush::Done);
    let mut next = 10;
    while server.fill().unwrap() == Fill::Read {
        while let Some((id, _fd)) = take_pool(&mut server) {
            assert_eq!(id, next);
            next += 1;
        }
    }
    assert_eq!(next, 10 + count);
}

#[test]
fn a_message_split_across_reads_is_delivered_once_complete() {
    let (mut peer, mut conn) = raw();
    let mut out = Out::default();
    wl_surface::req::attach(&mut out, 5, Some(6), 7, 8).unwrap();
    for (index, byte) in out.bytes.iter().enumerate() {
        peer.write_all(&[*byte]).unwrap();
        assert_eq!(conn.fill().unwrap(), Fill::Read);
        let complete = conn.next_message().unwrap().is_some();
        assert_eq!(complete, index + 1 == out.bytes.len());
    }
    assert_eq!(conn.fill().unwrap(), Fill::WouldBlock);
}

#[test]
fn the_last_read_is_visible() {
    let (mut peer, mut conn) = raw();
    for chunk in [&[1_u8, 2, 3][..], &[4]] {
        peer.write_all(chunk).unwrap();
        conn.fill().unwrap();
        assert_eq!(conn.last_read(), chunk);
    }
    assert_eq!(conn.fill().unwrap(), Fill::WouldBlock);
    assert!(conn.last_read().is_empty());
}

#[test]
fn injected_bytes_and_descriptors_read_like_received_ones() {
    let (_peer, mut conn) = raw();
    let mut out = Out::default();
    wl_shm::req::create_pool(&mut out, 3, 9, null_fd(), 64).unwrap();
    let (first, rest) = out.bytes.split_at(5);
    conn.inject(first, out.fds.drain(..)).unwrap();
    assert_eq!((conn.last_read(), conn.last_read_fds().count()), (first, 1));
    assert!(conn.next_message().unwrap().is_none());
    conn.inject(rest, []).unwrap();
    assert_eq!(conn.last_read_fds().count(), 0);
    assert_eq!(take_pool(&mut conn).unwrap().0, 9);
}

#[test]
fn rejects_injecting_more_than_fits_or_too_many_descriptors() {
    let (_peer, mut conn) = raw();
    let big = vec![0; 3 * 4096];
    assert!(matches!(conn.inject(&big, []), Err(ReadError::NoRoom)));
    let many = (0..=MAX_QUEUED_FDS).map(|_| null_fd());
    assert!(matches!(conn.inject(&[], many), Err(ReadError::TooManyFds)));
}

#[test]
fn the_last_read_names_its_descriptors() {
    let (mut client, mut server) = pair(4096);
    pool(&mut client, 4, null_fd());
    client.flush().unwrap();
    server.fill().unwrap();
    assert_eq!(server.last_read_fds().count(), 1);
    assert_eq!(server.fill().unwrap(), Fill::WouldBlock);
    assert_eq!(server.last_read_fds().count(), 0);
}

#[test]
fn reading_stops_when_full_and_resumes_after_messages_are_taken() {
    let (mut peer, mut conn) = raw();
    let mut out = Out::default();
    for _ in 0..1000 {
        wl_display::req::sync(&mut out, 1, 2).unwrap();
    }
    peer.write_all(&out.bytes).unwrap();
    let mut taken = 0;
    let mut was_full = false;
    loop {
        match conn.fill().unwrap() {
            Fill::Read => {}
            Fill::Full => was_full = true,
            Fill::WouldBlock => break,
            Fill::Closed => panic!("closed"),
        }
        if conn.fill().unwrap() == Fill::Full {
            was_full = true;
        }
        while conn.next_message().unwrap().is_some() {
            taken += 1;
        }
    }
    assert_eq!(taken, 1000);
    assert!(was_full);
}

#[test]
fn accepts_sizes_from_the_header_to_the_maximum() {
    for size in [8_u32, 12, 4096] {
        let (mut peer, mut conn) = raw();
        let mut bytes = vec![0; size as usize];
        bytes[4..8].copy_from_slice(&(size << 16).to_ne_bytes());
        peer.write_all(&bytes).unwrap();
        conn.fill().unwrap();
        let message = conn.next_message().unwrap().unwrap();
        assert_eq!(message.body.len(), size as usize - 8);
    }
}

#[test]
fn rejects_impossible_sizes() {
    for size in [0_u32, 4, 9, 4100, 0xffff] {
        let (mut peer, mut conn) = raw();
        peer.write_all(&1_u32.to_ne_bytes()).unwrap();
        peer.write_all(&(size << 16).to_ne_bytes()).unwrap();
        conn.fill().unwrap();
        let result = conn.next_message().map(|m| m.is_some());
        assert!(matches!(result, Err(ReadError::BadSize(s)) if s == size as usize));
    }
}

/// Sends bare bytes carrying descriptors, which no message ever claims.
fn pile_up(sends: usize) -> Result<(), ReadError> {
    let (peer, mut conn) = raw();
    let fd = null_fd();
    let fds = [fd.as_raw_fd(); FDS_PER_SEND];
    for _ in 0..sends {
        sys::send(peer.as_fd(), &[0], &fds).unwrap();
        conn.fill()?;
    }
    Ok(())
}

#[test]
fn accepts_descriptors_up_to_the_limit() {
    assert!(pile_up(MAX_QUEUED_FDS / FDS_PER_SEND).is_ok());
}

#[test]
fn rejects_a_peer_that_piles_up_descriptors() {
    let result = pile_up(MAX_QUEUED_FDS / FDS_PER_SEND + 1);
    assert!(matches!(result, Err(ReadError::TooManyFds)));
}

#[test]
fn a_peer_that_stops_reading_overflows_at_the_cap() {
    let (mut server, client) = pair(8192);
    let mut sent = 0;
    let error = loop {
        match server.send(|out| wl_display::ev::delete_id(out, 1, 2)) {
            Ok(()) => sent += 1,
            Err(error) => break error,
        }
        assert!(sent < 1_000_000, "never overflowed");
    };
    assert!(matches!(error, SendError::Overflow));
    assert!(server.outgoing.pending() <= 8192 + 12);
    assert_eq!(server.flush().unwrap(), Flush::Pending);
    let after = server.send(|out| wl_display::ev::delete_id(out, 1, 2));
    assert!(matches!(after, Err(SendError::Overflow)));
    drop(client);
}

#[test]
fn a_peer_that_keeps_reading_never_overflows() {
    let (mut server, mut client) = pair(64);
    let mut received = 0;
    for _ in 0..2000 {
        server
            .send(|out| wl_display::ev::delete_id(out, 1, 2))
            .unwrap();
        while client.fill().unwrap() == Fill::Read {
            while client.next_message().unwrap().is_some() {
                received += 1;
            }
        }
    }
    assert_eq!(server.flush().unwrap(), Flush::Done);
    while client.fill().unwrap() == Fill::Read {
        while client.next_message().unwrap().is_some() {
            received += 1;
        }
    }
    assert_eq!(received, 2000);
}

#[test]
fn an_unencodable_message_queues_nothing() {
    let (mut server, _client) = pair(4096);
    let result = server.send(|out| {
        wl_shm::req::create_pool(out, 3, 4, null_fd(), 64)?;
        Err(Error::Null)
    });
    assert!(matches!(result, Err(SendError::Message(Error::Null))));
    assert_eq!(server.outgoing.pending(), 0);
}

#[test]
fn a_closed_peer_is_reported_not_signalled() {
    let (mut server, client) = pair(4096);
    drop(client);
    assert_eq!(server.fill().unwrap(), Fill::Closed);
    server
        .send(|out| wl_display::ev::delete_id(out, 1, 2))
        .unwrap();
    assert_eq!(
        server.flush().unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
}

#[test]
fn a_message_unread_comes_again_before_the_next() {
    let (mut client, mut server) = pair(4096);
    for id in [7, 8] {
        client
            .send(|out| wl_display::req::sync(out, 1, id))
            .unwrap();
    }
    client.flush().unwrap();
    server.fill().unwrap();
    let mut read = |again: bool| {
        let message = server.next_message().unwrap().unwrap();
        let (length, id) = (message.length(), message.body[0]);
        if again {
            server.incoming.unread(length);
        }
        id
    };
    let ids = [read(true), read(true), read(false), read(false)];
    assert_eq!(ids, [7, 7, 7, 8]);
    assert!(server.next_message().unwrap().is_none());
}
