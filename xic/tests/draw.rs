//! Clients' pixels on the monitor.

mod client;

use std::os::unix::fs::FileExt;

use client::{Shell, TestClient, Window, pool_file, screen};
use wire::proto::wl_shm::format;
use wire::proto::{wl_subsurface, wl_surface, xdg_toplevel};
use xic::config;
use xic::event_loop::EventLoop;
use xic::render::cpu::{Canvas, damage};
use xic::render::scene::Scene;

const AT: usize = 4;
/// Premultiplied half white over `config::BACKGROUND`.
const HALF_WHITE: u32 = 0x8e_8f90;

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
    settle(server);
    window
}

/// Lets every animation end.
fn settle(server: &mut EventLoop) {
    while server.desktop().animating() {
        step(server);
    }
}

fn step(server: &mut EventLoop) {
    server.advance(std::time::Duration::from_millis(16));
    server.frame();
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
    // What the buffer leaves of its window uncovered shows what is behind.
    assert_eq!(pixel(&mut server, AT + 2, AT), config::BACKGROUND);
    assert_eq!(pixel(&mut server, 0, 0), config::BACKGROUND);
}

#[test]
fn alpha_lets_what_is_behind_through_and_scale_two_halves_the_size() {
    let (mut server, mut c, s) = setup();
    // Premultiplied half white over what is behind the window: no black of
    // ours in between, though the window is not set to be seen through.
    let (buffer, _) = painted(&mut c, s, 4, &[0x8080_8080; 16], format::ARGB8888);
    let window = show(&mut server, &mut c, s, buffer);
    assert_eq!(pixel(&mut server, AT + 3, AT + 3), HALF_WHITE);
    c.send(|out| wl_surface::req::set_buffer_scale(out, window.surface, 2));
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, AT + 1, AT + 1), HALF_WHITE);
    assert_eq!(pixel(&mut server, AT + 2, AT), config::BACKGROUND);
    // Fullscreen it hides all there is behind it, with black.
    c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None));
    c.roundtrip(&mut server);
    settle(&mut server);
    assert_eq!(pixel(&mut server, 1, 1), 0x80_8080);
    assert_eq!(pixel(&mut server, 2, 0), config::WINDOW_BACKGROUND);
}

/// Draws into `kept` only what differs from the picture it holds, as a
/// backend does.
fn redraw(server: &mut EventLoop, kept: &mut (Scene, Vec<u32>)) {
    server.with_pixels(|scene, pixels| {
        let mut areas = Vec::new();
        let old = (!kept.1.is_empty()).then_some(&kept.0);
        damage(old, scene, &mut areas);
        kept.1.resize((scene.size.w * scene.size.h) as usize, !0);
        let mut canvas = Canvas {
            pixels: &mut kept.1,
            size: scene.size,
        };
        canvas.draw(scene, &areas, pixels);
        kept.0.copy_from(scene);
    });
}

#[test]
fn a_buffer_not_yet_its_windows_size_leaves_nothing_stale_behind() {
    let (mut server, mut c, s) = setup();
    let (large, _) = painted(&mut c, s, 64, &[0x33_3333; 4096], format::XRGB8888);
    let (small, _) = painted(&mut c, s, 4, &[0x44_4444; 16], format::XRGB8888);
    let window = show(&mut server, &mut c, s, large);
    let mut kept = (Scene::default(), Vec::new());
    redraw(&mut server, &mut kept);
    // Smaller, then a window of another size with the buffer still small.
    for fullscreen in [None, Some(true), Some(false)] {
        match fullscreen {
            None => c.attach(window.surface, Some(small)),
            Some(true) => {
                c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None))
            }
            Some(false) => c.send(|out| xdg_toplevel::req::unset_fullscreen(out, window.toplevel)),
        }
        c.commit(window.surface);
        c.roundtrip(&mut server);
        loop {
            redraw(&mut server, &mut kept);
            assert!(kept.1 == server.picture().1, "stale after {fullscreen:?}");
            if !server.desktop().animating() {
                break;
            }
            step(&mut server);
        }
    }
    assert_eq!(pixel(&mut server, AT + 32, AT + 32), config::BACKGROUND);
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
