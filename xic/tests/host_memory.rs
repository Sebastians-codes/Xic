//! What a renderer is told of clients' shared memory it may read where it is,
//! and that a buffer it reads from isn't given back under it.

mod client;

use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;

use client::{Seen, Shell, TestClient, screen};
use xic::event_loop::EventLoop;
use xic::render::cpu::Pixels;
use xic::render::scene::{Content, SurfaceKey};

const BYTES: i32 = 4096;

/// Shared memory its client can never shrink.
fn sealed_file(written: bool) -> OwnedFd {
    let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
    // SAFETY: the name is a NUL-terminated literal.
    let raw = unsafe { libc::memfd_create(c"sealed".as_ptr(), flags) };
    assert!(raw >= 0);
    // SAFETY: a descriptor just created and owned by nothing else.
    let file = File::from(unsafe { OwnedFd::from_raw_fd(raw) });
    file.set_len(BYTES as u64).unwrap();
    if written {
        file.write_all_at(&[0; BYTES as usize], 0).unwrap();
    }
    // SAFETY: adds a seal to our own descriptor.
    let done = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) };
    assert_eq!(done, 0);
    file.into()
}

/// A window showing a 4x4 buffer of `fd`; with the buffer's object.
fn showing(fd: OwnedFd) -> (EventLoop, TestClient, Shell, u32, u32) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let pool = c.pool(s.graphics, fd, BYTES);
    let buffer = c.buffer_in(pool, [0, 4, 4, 16], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    (server, c, s, window.surface, buffer)
}

fn surfaces(server: &mut EventLoop) -> Vec<SurfaceKey> {
    server.with_pixels(|scene, _| {
        let shown = scene.elements.iter().filter_map(|e| match e.content {
            Content::Surface(shown) => Some(shown.key),
            _ => None,
        });
        shown.collect()
    })
}

#[test]
fn a_sealed_pool_is_offered_to_be_read_where_it_is_and_another_is_not() {
    let offered = |fd| {
        let (mut server, ..) = showing(fd);
        let key = surfaces(&mut server)[0];
        server.with_pixels(|_, pixels| pixels.host(key).map(|h| (h.length, h.offset, h.stride)))
    };
    assert_eq!(offered(sealed_file(true)), Some((BYTES as usize, 0, 16)));
    assert_eq!(offered(sealed_file(false)), None, "all holes");
    assert_eq!(offered(client::pool_file(BYTES as u64)), None);
}

#[test]
fn a_buffer_being_read_is_given_back_only_once_the_reading_is_done() {
    let (mut server, mut c, s, surface, first) = showing(sealed_file(true));
    let key = surfaces(&mut server)[0];
    server.with_pixels(|_, pixels| pixels.pin(key));
    c.seen.clear();
    let second = c.buffer(s.graphics);
    c.attach(surface, Some(second));
    c.commit(surface);
    c.roundtrip(&mut server);
    assert!(!c.seen.contains(&Seen::Released(first)), "still read");
    server.with_pixels(|_, pixels| pixels.unpin());
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Released(first)));
}

#[test]
fn a_buffer_nobody_reads_is_given_back_when_replaced() {
    let (mut server, mut c, s, surface, first) = showing(sealed_file(true));
    c.seen.clear();
    let second = c.buffer(s.graphics);
    c.attach(surface, Some(second));
    c.commit(surface);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Released(first)));
}
