//! Clients' pixels on the monitor.

mod client;

use std::os::unix::fs::FileExt;

use client::{Shell, TestClient, Window, pool_file, screen};
use wire::proto::wl_shm::format;
use wire::proto::{wl_subsurface, wl_surface};
use xic::config;
use xic::event_loop::EventLoop;

const AT: usize = 4;

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    (server, c, s)
}

/// A pool holding `pixels`, `width` to a row, and a buffer of it.
fn painted(
    c: &mut TestClient,
    s: Shell,
    width: i32,
    pixels: &[u32],
    kind: u32,
) -> (u32, std::fs::File) {
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_ne_bytes()).collect();
    let fd = pool_file(bytes.len() as u64);
    let file = std::fs::File::from(fd.try_clone().unwrap());
    file.write_all_at(&bytes, 0).unwrap();
    let pool = c.pool(s.graphics, fd, bytes.len() as i32);
    let height = pixels.len() as i32 / width;
    (c.buffer_in(pool, [0, width, height, width * 4], kind), file)
}

fn show(server: &mut EventLoop, c: &mut TestClient, s: Shell, buffer: u32) -> Window {
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    // Grown in, as these look at it whole.
    while server.desktop().animating() {
        server.advance(std::time::Duration::from_millis(16));
        server.frame();
    }
    window
}

fn pixel(server: &mut EventLoop, x: usize, y: usize) -> u32 {
    let (size, pixels) = server.picture();
    pixels[y * size.w as usize + x] & 0x00ff_ffff
}

#[test]
fn a_clients_buffer_is_drawn_where_its_window_is() {
    let (mut server, mut c, s) = setup();
    let (buffer, _) = painted(
        &mut c,
        s,
        2,
        &[0x11_2233, 0x44_5566, 0x77_8899, 0xaa_bbcc],
        format::XRGB8888,
    );
    show(&mut server, &mut c, s, buffer);
    assert_eq!(pixel(&mut server, AT, AT), 0x11_2233);
    assert_eq!(pixel(&mut server, AT + 1, AT + 1), 0xaa_bbcc);
    assert_eq!(pixel(&mut server, AT + 2, AT), config::WINDOW_BACKGROUND);
    assert_eq!(pixel(&mut server, 0, 0), config::BACKGROUND);
}

#[test]
fn alpha_lets_what_is_behind_through_and_scale_two_halves_the_size() {
    let (mut server, mut c, s) = setup();
    // Premultiplied half white over the black behind the window.
    let (buffer, _) = painted(&mut c, s, 4, &[0x8080_8080; 16], format::ARGB8888);
    let window = show(&mut server, &mut c, s, buffer);
    assert_eq!(pixel(&mut server, AT + 3, AT + 3), 0x80_8080);
    c.send(|out| wl_surface::req::set_buffer_scale(out, window.surface, 2));
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, AT + 1, AT + 1), 0x80_8080);
    assert_eq!(pixel(&mut server, AT + 2, AT), config::WINDOW_BACKGROUND);
}

#[test]
fn subsurfaces_are_drawn_over_their_parent() {
    let (mut server, mut c, s) = setup();
    let (base, _) = painted(&mut c, s, 4, &[0x11_1111; 16], format::XRGB8888);
    let window = show(&mut server, &mut c, s, base);
    let child = c.surface(s.graphics);
    let sub = c.subsurface(s.graphics, child, window.surface);
    c.send(|out| wl_subsurface::req::set_position(out, sub, 2, 1));
    let (top, _) = painted(&mut c, s, 1, &[0x22_2222], format::XRGB8888);
    c.attach(child, Some(top));
    c.commit(child);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, AT + 2, AT + 1), 0x22_2222);
    assert_eq!(pixel(&mut server, AT + 1, AT + 1), 0x11_1111);
}

#[test]
fn a_pool_shrunk_before_drawing_ends_only_its_client() {
    let (mut server, mut c, s) = setup();
    let (buffer, file) = painted(&mut c, s, 64, &[0x33_3333; 4096], format::XRGB8888);
    show(&mut server, &mut c, s, buffer);
    let mut other = TestClient::connect(&mut server);
    file.set_len(0).unwrap();
    server.picture();
    c.pump(&mut server);
    assert!(c.closed && c.error().is_some(), "{:?}", c.seen);
    other.get_registry();
    other.roundtrip(&mut server);
    assert_eq!(server.picture().1.len(), 2560 * 1600);
}
