//! Real toplevels on the layout: mapping, sizes, suspension, focus and
//! closing.

mod client;

use std::time::Duration;

use client::{HEIGHT, Seen, Shell, TestClient, Window, screen};
use layout::Size;
use wire::proto::xdg_toplevel::state;
use wire::proto::{wl_keyboard, xdg_toplevel, xdg_wm_base};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::PING_TIMEOUT;

const WHOLE: i32 = 2552;
const HALF: i32 = 1274;
const LOGO: u32 = 0x40;

fn connect(server: &mut EventLoop) -> (TestClient, Shell) {
    let mut client = TestClient::connect(server);
    client.get_registry();
    client.roundtrip(server);
    let shell = client.shell();
    client.roundtrip(server);
    (client, shell)
}

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let (client, shell) = connect(&mut server);
    (server, client, shell)
}

/// A key with Mod held, as the backend reports it.
fn chord(server: &mut EventLoop, code: u32) {
    for event in [
        Event::Modifiers(LOGO),
        Event::Key {
            code,
            pressed: true,
        },
        Event::Key {
            code,
            pressed: false,
        },
        Event::Modifiers(0),
    ] {
        server.input(Input::Backend(event));
    }
}

fn columns(server: &EventLoop) -> usize {
    let layout = server.desktop().layout();
    let current = layout.workspace(layout.current_workspace()).unwrap();
    current.columns().len()
}

/// Lets any scrolling finish.
fn settle(server: &mut EventLoop, client: &mut TestClient) {
    for _ in 0..200 {
        server.advance(Duration::from_millis(6));
        server.frame();
        if !server.desktop().animating() {
            break;
        }
    }
    client.pump(server);
}

#[test]
fn the_monitor_is_an_output() {
    let (mut server, mut c, _) = setup();
    let (name, version) = c.global("wl_output").unwrap();
    let output = c.bind(name, "wl_output", version);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Mode {
        output,
        refresh: 60_000,
        size: (2560, 1600)
    }));
    server.input(Input::Backend(Event::Resized(Size { w: 1920, h: 1080 })));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Mode {
        output,
        refresh: 60_000,
        size: (1920, 1080)
    }));
}

#[test]
fn a_toplevel_maps_only_after_configure_and_ack() {
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    // The size it will get, before it is on the strip at all.
    assert_eq!(c.told(window).0, (WHOLE, HEIGHT));
    assert_eq!(columns(&server), 0);
    c.acknowledge(window.xdg);
    c.commit(window.surface);
    c.pump(&mut server);
    assert_eq!(columns(&server), 0, "still no content");
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(columns(&server), 1);
    assert!(c.has_state(window, state::ACTIVATED));
}

#[test]
fn a_second_toplevel_shrinks_the_first_in_one_configure() {
    let (mut server, mut c, s) = setup();
    let first = c.open_window(&mut server, s);
    assert_eq!(c.told(first).0, (WHOLE, HEIGHT));
    c.seen.clear();
    let second = c.open_window(&mut server, s);
    assert_eq!(columns(&server), 2);
    assert_eq!(c.told(first).0, (HALF, HEIGHT));
    assert_eq!(c.told(second).0, (HALF, HEIGHT));
    let sizes = c
        .seen
        .iter()
        .filter(|e| matches!(e, Seen::Shape { object, .. } if *object == first.toplevel));
    assert_eq!(sizes.count(), 1, "{:?}", c.seen);
}

/// Three half columns; the first has scrolled out of sight.
fn three(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> [Window; 3] {
    let windows = [(); 3].map(|()| c.open_window(server, s));
    settle(server, c);
    windows
}

#[test]
fn an_off_screen_toplevel_is_suspended_and_gets_no_frames() {
    let (mut server, mut c, s) = setup();
    let [first, _, third] = three(&mut server, &mut c, s);
    assert!(c.has_state(first, state::SUSPENDED));
    assert!(!c.has_state(third, state::SUSPENDED));
    c.seen.clear();
    let hidden = c.frame(first.surface);
    c.commit(first.surface);
    let seen = c.frame(third.surface);
    c.commit(third.surface);
    c.pump(&mut server);
    server.frame();
    c.pump(&mut server);
    assert!(c.seen.contains(&Seen::Done(seen)));
    assert!(!c.seen.contains(&Seen::Done(hidden)));
    // Scrolled back into view, it hears so and draws again.
    chord(&mut server, key::H);
    chord(&mut server, key::H);
    settle(&mut server, &mut c);
    assert!(!c.has_state(first, state::SUSPENDED));
    assert!(c.seen.contains(&Seen::Done(hidden)));
}

#[test]
fn keyboard_focus_follows_the_layout() {
    let (mut server, mut c, s) = setup();
    let keyboard = c.keyboard(s);
    let first = c.open_window(&mut server, s);
    let second = c.open_window(&mut server, s);
    let entered = |w: Window| Seen::Entered {
        keyboard,
        surface: w.surface,
    };
    let left = |w: Window| Seen::Left {
        keyboard,
        surface: w.surface,
    };
    assert!(c.seen.contains(&entered(first)) && c.seen.contains(&left(first)));
    assert!(c.seen.contains(&entered(second)));
    assert!(!c.has_state(first, state::ACTIVATED));
    c.seen.clear();
    chord(&mut server, key::H);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&left(second)) && c.seen.contains(&entered(first)));
    assert!(c.has_state(first, state::ACTIVATED));
    // A keyboard made later learns where focus is.
    let late = c.keyboard(s);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Entered {
        keyboard: late,
        surface: first.surface
    }));
}

#[test]
fn keyboards_get_the_backends_keymap_if_there_is_one() {
    let (mut server, mut c, s) = setup();
    c.keyboard(s);
    c.roundtrip(&mut server);
    let none = wl_keyboard::keymap_format::NO_KEYMAP;
    assert!(c.seen.contains(&Seen::Keymap {
        format: none,
        size: 0
    }));
    let keymap = client::pool_file(100);
    server.input(Input::Keymap(keymap, 100));
    c.keyboard(s);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Keymap {
        format: wl_keyboard::keymap_format::XKB_V1,
        size: 100
    }));
}

#[test]
fn windows_leave_the_layout_when_unmapped_destroyed_or_orphaned() {
    let (mut server, mut c, s) = setup();
    let (mut other, other_shell) = connect(&mut server);
    other.open_window(&mut server, other_shell);
    let a = c.open_window(&mut server, s);
    let b = c.open_window(&mut server, s);
    assert_eq!(columns(&server), 3);
    c.attach(a.surface, None);
    c.commit(a.surface);
    c.roundtrip(&mut server);
    assert_eq!(columns(&server), 2);
    c.destroy_toplevel(b);
    c.roundtrip(&mut server);
    assert_eq!(columns(&server), 1);
    drop(other);
    c.roundtrip(&mut server);
    assert_eq!(columns(&server), 0);
}

#[test]
fn a_window_that_unmaps_is_told_the_keyboard_left() {
    let (mut server, mut c, s) = setup();
    let keyboard = c.keyboard(s);
    let window = c.open_window(&mut server, s);
    c.attach(window.surface, None);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Left {
        keyboard,
        surface: window.surface
    }));
}

#[test]
fn an_unmapped_window_can_map_again() {
    let (mut server, mut c, s) = setup();
    let window = c.open_window(&mut server, s);
    c.attach(window.surface, None);
    c.commit(window.surface);
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(columns(&server), 1);
}

#[test]
fn closing_asks_the_client_and_waits_for_it() {
    let (mut server, mut c, s) = setup();
    let window = c.open_window(&mut server, s);
    chord(&mut server, key::Q);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::CloseAsked(window.toplevel)));
    assert!(c.seen.iter().any(|e| matches!(e, Seen::Ping(_))));
    assert_eq!(columns(&server), 1, "it closes when the client does");
    c.destroy_toplevel(window);
    c.roundtrip(&mut server);
    assert_eq!(columns(&server), 0);
}

/// Asks to close, waits too long, asks again.
fn closes_twice(answer: bool) -> TestClient {
    let (mut server, mut c, s) = setup();
    c.open_window(&mut server, s);
    chord(&mut server, key::Q);
    c.pump(&mut server);
    let serial = c.seen.iter().find_map(|e| match e {
        Seen::Ping(serial) => Some(*serial),
        _ => None,
    });
    if answer {
        let serial = serial.unwrap();
        c.send(|out| xdg_wm_base::req::pong(out, s.base, serial));
        c.pump(&mut server);
    }
    server.advance(PING_TIMEOUT);
    chord(&mut server, key::Q);
    c.pump(&mut server);
    c
}

#[test]
fn a_client_that_answers_pings_stays() {
    assert_eq!(closes_twice(true).error(), None);
}

#[test]
fn a_client_that_hangs_is_dropped_when_asked_again() {
    let c = closes_twice(false);
    assert_eq!(
        c.error().map(|e| e.1),
        Some(xdg_wm_base::error::UNRESPONSIVE)
    );
    assert!(c.closed);
}

#[test]
fn a_toplevel_can_ask_for_fullscreen_and_back() {
    let (mut server, mut c, s) = setup();
    let window = c.open_window(&mut server, s);
    c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None));
    c.roundtrip(&mut server);
    assert_eq!(c.told(window).0, (2560, 1600));
    assert!(c.has_state(window, state::FULLSCREEN));
    c.send(|out| xdg_toplevel::req::unset_fullscreen(out, window.toplevel));
    c.roundtrip(&mut server);
    assert_eq!(c.told(window).0, (WHOLE, HEIGHT));
}

#[test]
fn fullscreen_asked_before_mapping_applies_at_once() {
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None));
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert!(c.has_state(window, state::FULLSCREEN));
}

/// Every size and fullscreen state told to a client since `from`.
fn shapes(c: &TestClient, from: usize) -> Vec<((i32, i32), bool)> {
    let told = c.seen[from..].iter().filter_map(|s| match s {
        Seen::Shape { size, states, .. } => Some((*size, states.contains(&state::FULLSCREEN))),
        _ => None,
    });
    told.collect()
}

const SCREEN: ((i32, i32), bool) = ((2560, 1600), true);

/// A game draws its first picture at the size it is first told: that has to
/// be the screen's, and nothing else may be told on the way in.
#[test]
fn fullscreen_asked_before_the_first_commit_is_in_the_first_configure() {
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None));
    let from = c.seen.len();
    c.commit(window.surface);
    c.pump(&mut server);
    assert_eq!(shapes(&c, from), [SCREEN]);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert!(shapes(&c, from).iter().all(|&told| told == SCREEN));
}

#[test]
fn fullscreen_asked_between_the_first_configure_and_the_picture_is_answered_with_it() {
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    let from = c.seen.len();
    c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None));
    c.pump(&mut server);
    assert_eq!(shapes(&c, from), [SCREEN]);
    c.send(|out| xdg_toplevel::req::unset_fullscreen(out, window.toplevel));
    c.pump(&mut server);
    assert_eq!(shapes(&c, from)[1..], [((WHOLE, HEIGHT), false)]);
}
