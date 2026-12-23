//! The scratchpad's binds, and what a hidden window is told.

mod client;

use client::{Seen, TestClient, Window, screen};
use wire::proto::xdg_toplevel::state;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const LOGO: u32 = 0x40;
const SHIFT: u32 = 0x01;

fn chord(server: &mut EventLoop, held: u32, code: u32) {
    let pressed = |pressed| Event::Key { code, pressed };
    for event in [
        Event::Modifiers(held),
        pressed(true),
        pressed(false),
        Event::Modifiers(0),
    ] {
        server.input(Input::Backend(event));
    }
}

/// Whether a frame asked for now is answered by the next refresh.
fn draws(server: &mut EventLoop, c: &mut TestClient, window: Window) -> bool {
    c.seen.clear();
    let callback = c.frame(window.surface);
    c.commit(window.surface);
    c.roundtrip(server);
    server.frame();
    server.frame();
    c.pump(server);
    c.seen.contains(&Seen::Done(callback))
}

#[test]
fn accepts_a_window_sent_away_and_brought_back() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.roundtrip(&mut server);
    let first = c.open_window(&mut server, shell);
    let second = c.open_window(&mut server, shell);
    c.roundtrip(&mut server);
    assert!(draws(&mut server, &mut c, second));

    chord(&mut server, LOGO | SHIFT, key::S);
    c.roundtrip(&mut server);
    assert!(c.has_state(second, state::SUSPENDED));
    assert!(!c.has_state(second, state::ACTIVATED));
    assert!(c.has_state(first, state::ACTIVATED));
    assert!(!draws(&mut server, &mut c, second), "a hidden window drew");

    chord(&mut server, LOGO, key::S);
    c.roundtrip(&mut server);
    assert!(!c.has_state(second, state::SUSPENDED));
    assert!(c.has_state(second, state::ACTIVATED));
    assert!(!c.has_state(second, state::TILED_LEFT), "it floats");
    assert!(draws(&mut server, &mut c, second));

    chord(&mut server, LOGO, key::S);
    c.roundtrip(&mut server);
    assert!(c.has_state(second, state::SUSPENDED));
}
