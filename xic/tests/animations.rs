//! Windows growing in and shrinking out: a closed window's last buffer stays
//! drawn, unreleased, until it has faded, and then goes; once all is still,
//! nothing wakes the loop.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use xic::event_loop::{EventLoop, Input};
use xic::render::cpu::Pixels;
use xic::render::scene::Content;

const FRAME: Duration = Duration::from_millis(16);

/// With animations on, as the xic binary runs; tests begin with them off.
fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    server.input(Input::Set {
        key: "animations".into(),
        value: "on".into(),
    });
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let shell = client.shell();
    client.roundtrip(&mut server);
    (server, client, shell)
}

/// A mapped window and the buffer it shows.
fn open(server: &mut EventLoop, client: &mut TestClient, s: Shell) -> (Window, u32) {
    let window = client.unmapped(s);
    client.commit(window.surface);
    client.pump(server);
    client.acknowledge(window.xdg);
    let buffer = client.buffer(s.graphics);
    client.attach(window.surface, Some(buffer));
    client.commit(window.surface);
    client.pump(server);
    (window, buffer)
}

/// Frames until nothing moves.
fn settle(server: &mut EventLoop, client: &mut TestClient) {
    for _ in 0..100 {
        if !server.desktop().animating() {
            break;
        }
        server.advance(FRAME);
        server.frame();
    }
    assert!(!server.desktop().animating());
    client.pump(server);
}

fn frames(server: &mut EventLoop, client: &mut TestClient, count: u32) {
    for _ in 0..count {
        server.advance(FRAME);
        server.frame();
    }
    client.pump(server);
}

fn released(client: &TestClient, buffer: u32) -> bool {
    client.seen.contains(&Seen::Released(buffer))
}

/// The client surfaces drawn now, and whether each one's pixels are there.
fn drawn_surfaces(server: &mut EventLoop) -> Vec<bool> {
    server.with_pixels(|scene, pixels| {
        let surfaces = scene.elements.iter().filter_map(|e| match e.content {
            Content::Surface(shown) => Some(shown.key),
            _ => None,
        });
        surfaces.map(|key| pixels.image(key).is_some()).collect()
    })
}

#[test]
fn a_closed_window_s_buffer_is_kept_until_it_has_faded() {
    let (mut server, mut c, s) = setup();
    let (window, buffer) = open(&mut server, &mut c, s);
    settle(&mut server, &mut c);
    c.destroy_toplevel(window);
    c.destroy_buffer(buffer);
    c.pump(&mut server);
    assert!(!released(&c, buffer), "{:?}", c.seen);
    assert_eq!(server.server().remains().len(), 1);
    assert!(server.desktop().animating());
    frames(&mut server, &mut c, 3);
    // Still drawn from what was kept, though the client let go of it all.
    assert_eq!(drawn_surfaces(&mut server), [true]);
    settle(&mut server, &mut c);
    assert!(server.server().remains().is_empty());
    assert_eq!(drawn_surfaces(&mut server), Vec::<bool>::new());
}

#[test]
fn a_kept_buffer_goes_back_to_its_client_once_faded() {
    let (mut server, mut c, s) = setup();
    let (window, buffer) = open(&mut server, &mut c, s);
    settle(&mut server, &mut c);
    // Unmapped by taking its buffer away; the buffer itself lives on.
    c.attach(window.surface, None);
    c.commit(window.surface);
    c.pump(&mut server);
    assert!(!released(&c, buffer), "held while it fades");
    frames(&mut server, &mut c, 3);
    assert!(!released(&c, buffer));
    settle(&mut server, &mut c);
    assert!(released(&c, buffer), "{:?}", c.seen);
}

#[test]
fn with_animations_off_a_closed_window_s_buffer_goes_at_once() {
    let (mut server, mut c, s) = setup();
    server.input(Input::Set {
        key: "animations".into(),
        value: "off".into(),
    });
    let (window, buffer) = open(&mut server, &mut c, s);
    assert!(!server.desktop().animating(), "no growing in");
    c.attach(window.surface, None);
    c.commit(window.surface);
    c.pump(&mut server);
    assert!(released(&c, buffer), "{:?}", c.seen);
    assert!(server.server().remains().is_empty());
    assert!(!server.desktop().animating());
}

#[test]
fn a_client_that_leaves_has_its_window_faded_from_what_was_kept() {
    let (mut server, mut c, s) = setup();
    open(&mut server, &mut c, s);
    settle(&mut server, &mut c);
    drop(c);
    let mut other = TestClient::connect(&mut server);
    other.roundtrip(&mut server);
    assert_eq!(server.server().clients().count(), 1);
    assert_eq!(server.server().remains().len(), 1);
    assert_eq!(drawn_surfaces(&mut server), [true]);
    settle(&mut server, &mut other);
    assert!(server.server().remains().is_empty());
}

#[test]
fn a_window_mapped_again_while_fading_lets_go_of_what_was_kept() {
    let (mut server, mut c, s) = setup();
    let (window, buffer) = open(&mut server, &mut c, s);
    settle(&mut server, &mut c);
    c.attach(window.surface, None);
    c.commit(window.surface);
    c.pump(&mut server);
    assert_eq!(server.server().remains().len(), 1);
    // Mapped again: the initial commit, its configure, then a buffer.
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let again = c.buffer(s.graphics);
    c.attach(window.surface, Some(again));
    c.commit(window.surface);
    c.pump(&mut server);
    assert!(server.server().remains().is_empty());
    assert!(released(&c, buffer), "{:?}", c.seen);
    settle(&mut server, &mut c);
}

#[test]
fn once_everything_is_still_nothing_wakes_the_loop() {
    let (mut server, mut c, s) = setup();
    let (window, _) = open(&mut server, &mut c, s);
    let (second, _) = open(&mut server, &mut c, s);
    assert!(server.desktop().animating(), "growing in");
    settle(&mut server, &mut c);
    c.destroy_toplevel(second);
    c.pump(&mut server);
    assert!(
        server.desktop().animating(),
        "shrinking out, the other sliding"
    );
    settle(&mut server, &mut c);
    let mark = server.wakeups().total();
    for _ in 0..3 {
        assert_eq!(server.turn(Some(Duration::ZERO)).unwrap(), 0);
    }
    assert_eq!(server.wakeups().since(mark), 0);
    assert!(
        server
            .desktop()
            .layout()
            .drawn(layout_window(&server))
            .is_some()
    );
    let _ = window;
}

/// The one window left on the layout.
fn layout_window(server: &EventLoop) -> layout::WindowId {
    let layout = server.desktop().layout();
    let current = layout.workspace(layout.current_workspace()).unwrap();
    current.columns()[0].windows()[0]
}
