//! The monitor's scale: clients speak logical pixels, the window is drawn in
//! its own.

mod client;

use client::{HEIGHT, Seen, Shell, TestClient, Window, screen};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const RED: u32 = 0xff_0000;
const BTN_LEFT: u32 = 0x110;

fn set(server: &mut EventLoop, scale: &str) {
    server.input(Input::Set {
        key: "scale".into(),
        value: scale.into(),
    });
}

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let output = c.global("wl_output").unwrap();
    c.bind(output.0, "wl_output", output.1);
    c.roundtrip(&mut server);
    (server, c, s)
}

/// The size the window was last configured with.
fn configured(c: &TestClient, window: Window) -> (i32, i32) {
    let found = c.seen.iter().rev().find_map(|s| match s {
        Seen::Shape { object, size, .. } if *object == window.toplevel => Some(*size),
        _ => None,
    });
    found.expect("configured")
}

fn heard(c: &TestClient) -> (Option<(i32, i32)>, Option<i32>, Option<u32>) {
    let last = |find: fn(&Seen) -> bool| c.seen.iter().rev().find(|s| find(s)).cloned();
    let mode = last(|s| matches!(s, Seen::Mode { .. })).map(|s| match s {
        Seen::Mode { size, .. } => size,
        _ => unreachable!(),
    });
    let whole = last(|s| matches!(s, Seen::OutputScale(_))).map(|s| match s {
        Seen::OutputScale(factor) => factor,
        _ => unreachable!(),
    });
    let fraction = last(|s| matches!(s, Seen::Scale(_))).map(|s| match s {
        Seen::Scale(scale) => scale,
        _ => unreachable!(),
    });
    (mode, whole, fraction)
}

#[test]
fn clients_are_told_the_mode_the_scale_and_a_logical_size() {
    let (mut server, mut c, s) = setup();
    let window = c.open_window(&mut server, s);
    let manager = c.bound("wp_fractional_scale_manager_v1");
    c.fraction(manager, window.surface);
    c.roundtrip(&mut server);
    assert_eq!(heard(&c), (Some((2560, 1600)), Some(1), Some(120)));
    assert_eq!(configured(&c, window), (2552, HEIGHT));
    set(&mut server, "2");
    c.roundtrip(&mut server);
    // The window's pixels stay; what is laid out on them halves.
    assert_eq!(heard(&c), (Some((2560, 1600)), Some(2), Some(240)));
    assert_eq!(configured(&c, window), (1272, 792));
    set(&mut server, "1.5");
    c.roundtrip(&mut server);
    assert_eq!(heard(&c), (Some((2560, 1600)), Some(2), Some(180)));
    set(&mut server, "1");
    c.roundtrip(&mut server);
    assert_eq!(heard(&c), (Some((2560, 1600)), Some(1), Some(120)));
    assert_eq!(configured(&c, window), (2552, HEIGHT));
    // A surface asking now hears what holds now.
    set(&mut server, "1.25");
    let other = c.surface(s.graphics);
    c.fraction(manager, other);
    c.roundtrip(&mut server);
    assert_eq!(heard(&c).2, Some(150));
}

#[test]
fn a_scaled_window_is_drawn_and_pointed_at_on_the_windows_pixels() {
    let (mut server, mut c, s) = setup();
    set(&mut server, "2");
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    // A buffer of the logical size: drawn twice as large.
    let size = configured(&c, window);
    let buffer = c.painted(s.graphics, size, RED);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    let (drawn, pixels) = server.picture();
    assert_eq!((drawn.w, drawn.h), (2560, 1600));
    let at = |x: usize, y: usize| pixels[y * 2560 + x] & 0x00ff_ffff;
    assert_eq!((at(8, 8), at(2551, 1591)), (RED, RED));
    assert_ne!(at(1, 1), RED, "the gap is scaled too");
    // The host's pointer at (208, 108) of the window is at (100, 50) of it.
    let pointer = c.pointer(s);
    c.roundtrip(&mut server);
    server.input(Input::Backend(Event::Pointer { x: 208, y: 108 }));
    for pressed in [true, false] {
        let code = BTN_LEFT;
        server.input(Input::Backend(Event::Button { code, pressed }));
    }
    c.roundtrip(&mut server);
    let pointed = c.seen.iter().any(|s| {
        matches!(s, Seen::Pointed { surface, at } if *surface == window.surface && *at == (100, 50))
    });
    assert!(pointed, "{pointer} {:?}", c.seen);
}
