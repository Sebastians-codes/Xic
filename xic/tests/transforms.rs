//! Buffers a client turned or mirrored: drawn, sized and pointed at as the
//! surface they are.

mod client;

use client::{Seen, Shell, TestClient, Window, pool_file, screen};
use std::os::unix::fs::FileExt;
use wire::proto::wl_shm::format;
use wire::proto::{wl_pointer, wl_surface, wp_viewport};
use xic::backend::Event;
use xic::config;
use xic::event_loop::{EventLoop, Input};

/// Where the first window's surface begins.
const AT: i32 = 4;
/// The surface's size in most tests.
const SIZE: (i32, i32) = (3, 2);

/// A colour that tells which pixel of the surface it is.
fn colour((x, y): (i32, i32)) -> u32 {
    0x40_0000 + (x as u32 * 0x30) * 0x100 + y as u32 * 0x50
}

/// Where a client that applies `wl_output` transform `value` to content of
/// size `of` puts the content's pixel `at`: mirrored around a vertical axis
/// first for the flipped ones, then turned counter-clockwise by quarters.
fn put(value: i32, at: (i32, i32), of: (i32, i32)) -> ((i32, i32), (i32, i32)) {
    let (mut at, mut of) = (at, of);
    if value >= 4 {
        at.0 = of.0 - 1 - at.0;
    }
    for _ in 0..value % 4 {
        at = (at.1, of.0 - 1 - at.0);
        of = (of.1, of.0);
    }
    (at, of)
}

/// The pixels of a buffer holding `content`, `size` large, turned by
/// `value`, and the buffer's size.
fn turned(value: i32, size: (i32, i32), content: impl Fn((i32, i32)) -> u32) -> (Vec<u32>, i32) {
    let (_, buffer) = put(value, (0, 0), size);
    let mut pixels = vec![0; (size.0 * size.1) as usize];
    for y in 0..size.1 {
        for x in 0..size.0 {
            let ((bx, by), _) = put(value, (x, y), size);
            pixels[(by * buffer.0 + bx) as usize] = content((x, y));
        }
    }
    (pixels, buffer.0)
}

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    (server, c, s)
}

fn buffer(c: &mut TestClient, s: Shell, (pixels, width): &(Vec<u32>, i32)) -> u32 {
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| p.to_ne_bytes()).collect();
    let fd = pool_file(bytes.len() as u64);
    let file = std::fs::File::from(fd.try_clone().unwrap());
    file.write_all_at(&bytes, 0).unwrap();
    let pool = c.pool(s.graphics, fd, bytes.len() as i32);
    let height = pixels.len() as i32 / width;
    c.buffer_in(pool, [0, *width, height, width * 4], format::XRGB8888)
}

/// A window showing `buffer` turned by `value` at `scale`.
fn show(
    server: &mut EventLoop,
    c: &mut TestClient,
    s: Shell,
    buffer: u32,
    (value, scale): (i32, i32),
) -> Window {
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let surface = window.surface;
    c.send(|out| wl_surface::req::set_buffer_transform(out, surface, value));
    c.send(|out| wl_surface::req::set_buffer_scale(out, surface, scale));
    c.attach(surface, Some(buffer));
    c.commit(surface);
    c.roundtrip(server);
    window
}

/// What is drawn over the surface's first `size` pixels, row after row.
fn drawn(server: &mut EventLoop, size: (i32, i32)) -> Vec<u32> {
    let (screen, pixels) = server.picture();
    let at = |x: i32, y: i32| pixels[((AT + y) * screen.w + AT + x) as usize] & 0x00ff_ffff;
    let rows = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
    rows.map(|(x, y)| at(x, y)).collect()
}

fn wanted(from: (i32, i32), size: (i32, i32)) -> Vec<u32> {
    let rows = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
    rows.map(|(x, y)| colour((from.0 + x, from.1 + y)))
        .collect()
}

#[test]
fn every_transform_is_undone_in_what_is_drawn_and_in_the_surface_size() {
    for value in 0..8 {
        let (mut server, mut c, s) = setup();
        let held = buffer(&mut c, s, &turned(value, SIZE, colour));
        show(&mut server, &mut c, s, held, (value, 1));
        assert_eq!(drawn(&mut server, SIZE), wanted((0, 0), SIZE), "{value}");
        let (screen, pixels) = server.picture();
        let beyond = |x: i32, y: i32| pixels[(y * screen.w + x) as usize] & 0x00ff_ffff;
        assert_eq!(
            beyond(AT + SIZE.0, AT),
            config::WINDOW_BACKGROUND,
            "{value}"
        );
        assert_eq!(
            beyond(AT, AT + SIZE.1),
            config::WINDOW_BACKGROUND,
            "{value}"
        );
    }
}

#[test]
fn the_scale_applies_to_the_buffer_with_the_transform_undone() {
    for value in [1, 6] {
        let (mut server, mut c, s) = setup();
        let doubled = |(x, y): (i32, i32)| colour((x / 2, y / 2));
        let held = buffer(&mut c, s, &turned(value, (6, 4), doubled));
        show(&mut server, &mut c, s, held, (value, 2));
        assert_eq!(drawn(&mut server, SIZE), wanted((0, 0), SIZE), "{value}");
    }
}

#[test]
fn a_viewport_crops_the_surface_not_the_buffer() {
    let (mut server, mut c, s) = setup();
    let held = buffer(&mut c, s, &turned(1, SIZE, colour));
    let window = show(&mut server, &mut c, s, held, (1, 1));
    let viewporter = c.bound("wp_viewporter");
    let viewport = c.viewport(viewporter, window.surface);
    c.crop(viewport, [1, 0, 2, 2]);
    c.send(|out| wp_viewport::req::set_destination(out, viewport, 2, 2));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(drawn(&mut server, (2, 2)), wanted((1, 0), (2, 2)));
}

#[test]
fn the_pointer_is_told_where_it_is_on_the_surface_not_in_the_buffer() {
    let (mut server, mut c, s) = setup();
    // Three wide, from a buffer two wide.
    let held = buffer(&mut c, s, &turned(3, SIZE, colour));
    c.pointer(s);
    let window = show(&mut server, &mut c, s, held, (3, 1));
    let mut over = |server: &mut EventLoop, x, y| {
        c.seen.clear();
        server.input(Input::Backend(Event::Pointer { x, y }));
        c.roundtrip(server);
        c.seen.iter().find_map(|e| match *e {
            Seen::Pointed { surface, at } if surface == window.surface => Some(at),
            _ => None,
        })
    };
    assert_eq!(over(&mut server, AT + 2, AT + 1), Some((2, 1)));
    assert_eq!(over(&mut server, 600, 600), None);
    assert_eq!(over(&mut server, AT, AT + 2), None, "below the surface");
}

#[test]
fn a_turned_cursor_surface_is_passed_on_upright() {
    let (mut server, mut c, s) = setup();
    let pointer = c.pointer(s);
    let held = buffer(&mut c, s, &turned(0, SIZE, colour));
    show(&mut server, &mut c, s, held, (0, 1));
    server.input(Input::Backend(Event::Pointer { x: AT, y: AT }));
    c.roundtrip(&mut server);
    let (cursor, serial) = (c.surface(s.graphics), c.pointer_serial);
    let held = buffer(&mut c, s, &turned(5, SIZE, colour));
    c.send(|out| wl_surface::req::set_buffer_transform(out, cursor, 5));
    c.attach(cursor, Some(held));
    c.commit(cursor);
    c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(cursor), 0, 0));
    c.roundtrip(&mut server);
    let mut pixels = Vec::new();
    assert_eq!(server.cursor_image(&mut pixels), Some(SIZE));
    let colours: Vec<_> = pixels.iter().map(|p| p & 0x00ff_ffff).collect();
    assert_eq!(colours, wanted((0, 0), SIZE));
}
