//! `alpha-modifier-v1`: a surface is drawn as faint as its client asks, from
//! the commit on that follows, and whole again without the object.

mod client;

use std::os::unix::fs::FileExt;

use client::{Shell, TestClient, Window, pool_file, screen};
use wire::proto::wl_shm::format;
use wire::proto::{
    Iface, wl_surface, wp_alpha_modifier_surface_v1 as modifier, wp_alpha_modifier_v1 as manager,
};
use xic::config;
use xic::event_loop::EventLoop;

/// Where the first window's surface begins.
const AT: usize = 4;
const HALF: u32 = 0x8000_0000;

/// A window of white pixels, and an alpha modifier for it.
fn setup() -> (EventLoop, TestClient, Shell, Window, u32) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    let fd = pool_file(64);
    let file = std::fs::File::from(fd.try_clone().unwrap());
    file.write_all_at(&[0xff; 64], 0).unwrap();
    let pool = c.pool(s.graphics, fd, 64);
    let buffer = c.buffer_in(pool, [0, 4, 4, 16], format::XRGB8888);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    let made = modifier_of(&mut c, window.surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    (server, c, s, window, made)
}

fn modifier_of(c: &mut TestClient, surface: u32) -> u32 {
    let from = c.bound("wp_alpha_modifier_v1");
    let id = c.new_object(Iface::WpAlphaModifierSurfaceV1);
    c.send(|out| manager::req::get_surface(out, from, id, surface));
    id
}

fn pixel(server: &mut EventLoop) -> u32 {
    let (size, pixels) = server.picture();
    pixels[AT * size.w as usize + AT] & 0x00ff_ffff
}

fn multiply(c: &mut TestClient, id: u32, factor: u32) {
    c.send(|out| modifier::req::set_multiplier(out, id, factor));
}

#[test]
fn a_surface_is_as_faint_as_asked_from_its_next_commit_on() {
    let (mut server, mut c, _, window, id) = setup();
    assert_eq!(pixel(&mut server), 0xff_ffff);
    multiply(&mut c, id, HALF);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server), 0xff_ffff, "not committed yet");
    c.commit(window.surface);
    c.roundtrip(&mut server);
    let seen = pixel(&mut server);
    for shift in [0, 8, 16] {
        let wanted = (0xff + (config::BACKGROUND >> shift & 0xff)) / 2;
        assert!((seen >> shift & 0xff).abs_diff(wanted) <= 1, "{seen:x}");
    }
    multiply(&mut c, id, 0);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server), config::BACKGROUND);
    // Without the object it is whole again, once committed.
    c.send(|out| modifier::req::destroy(out, id));
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server), config::BACKGROUND);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server), 0xff_ffff);
    // And may be given another.
    modifier_of(&mut c, window.surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
}

#[test]
fn a_second_modifier_and_one_whose_surface_is_gone_are_errors() {
    let (mut server, mut c, _, window, _) = setup();
    modifier_of(&mut c, window.surface);
    c.pump(&mut server);
    assert_eq!(
        c.error().map(|e| e.1),
        Some(manager::error::ALREADY_CONSTRUCTED)
    );

    let (mut server, mut c, s, ..) = setup();
    let surface = c.surface(s.graphics);
    let id = modifier_of(&mut c, surface);
    c.send(|out| wl_surface::req::destroy(out, surface));
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    multiply(&mut c, id, HALF);
    c.pump(&mut server);
    assert_eq!(c.error(), Some((id, modifier::error::NO_SURFACE)));
}
