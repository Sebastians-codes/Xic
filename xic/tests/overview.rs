//! The overview's input: what is drawn small takes no client's pointer or
//! keys, and a click there goes to the window under it.

mod client;

use client::{Seen, TestClient, Window, screen};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const LOGO: u32 = 0x40;
const LEFT_BUTTON: u32 = 0x110;
const TAB: u32 = 15;
const ESC: u32 = 1;
const H: u32 = 35;

fn input(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn key(server: &mut EventLoop, code: u32, held: u32) {
    input(server, Event::Modifiers(held));
    for pressed in [true, false] {
        input(server, Event::Key { code, pressed });
    }
    input(server, Event::Modifiers(0));
}

fn click(server: &mut EventLoop, x: i32, y: i32) {
    input(server, Event::Pointer { x, y });
    for pressed in [true, false] {
        let code = LEFT_BUTTON;
        input(server, Event::Button { code, pressed });
    }
}

struct Open {
    server: EventLoop,
    c: TestClient,
    windows: [Window; 2],
}

/// Two columns, the second focused, and the overview open over them.
fn open() -> Open {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.pointer(s);
    c.keyboard(s);
    let windows = [(); 2].map(|()| {
        let window = c.open_window(&mut server, s);
        c.acknowledge(window.xdg);
        c.commit(window.surface);
        window
    });
    key(&mut server, TAB, LOGO);
    c.roundtrip(&mut server);
    c.seen.clear();
    Open { server, c, windows }
}

impl Open {
    /// Which of the two has the keyboard, once all is said.
    fn focused(&mut self) -> Option<usize> {
        self.c.roundtrip(&mut self.server);
        let entered = self.c.seen.iter().rev().find_map(|s| match s {
            Seen::Entered { surface, .. } => Some(*surface),
            _ => None,
        })?;
        self.windows.iter().position(|w| w.surface == entered)
    }

    fn heard_keys(&self) -> bool {
        self.c.seen.iter().any(|s| matches!(s, Seen::Key { .. }))
    }
}

#[test]
fn the_overview_takes_the_keys_and_esc_leaves() {
    let mut o = open();
    key(&mut o.server, H, 0);
    assert_eq!(o.focused(), Some(0), "{:?}", o.c.seen);
    assert!(!o.heard_keys(), "{:?}", o.c.seen);
    key(&mut o.server, ESC, 0);
    key(&mut o.server, H, 0);
    o.c.roundtrip(&mut o.server);
    assert!(o.heard_keys(), "{:?}", o.c.seen);
}

#[test]
fn a_click_on_a_window_drawn_small_focuses_it_and_leaves() {
    let mut o = open();
    // Left of the monitor's middle lies the first column, drawn small.
    click(&mut o.server, 1180, 800);
    assert_eq!(o.focused(), Some(0), "{:?}", o.c.seen);
    let button = |s: &Seen| matches!(s, Seen::Button { .. });
    assert!(!o.c.seen.iter().any(button), "{:?}", o.c.seen);
    key(&mut o.server, H, 0);
    o.c.roundtrip(&mut o.server);
    assert!(o.heard_keys(), "it is still open: {:?}", o.c.seen);
}

#[test]
fn a_click_on_nothing_only_leaves() {
    let mut o = open();
    click(&mut o.server, 10, 800);
    key(&mut o.server, H, 0);
    o.c.roundtrip(&mut o.server);
    assert!(o.heard_keys(), "{:?}", o.c.seen);
    assert!(o.focused().is_none_or(|at| at == 1), "{:?}", o.c.seen);
}

#[test]
fn the_pointer_is_over_no_window_while_it_is_drawn_small() {
    let mut o = open();
    input(&mut o.server, Event::Pointer { x: 100, y: 100 });
    input(&mut o.server, Event::Pointer { x: 600, y: 800 });
    o.c.roundtrip(&mut o.server);
    let motion = |s: &Seen| matches!(s, Seen::Motion(..));
    assert!(!o.c.seen.iter().any(motion), "{:?}", o.c.seen);
}
