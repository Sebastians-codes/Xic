//! Mod+U: to the window that asked for attention longest ago, and with none
//! left back to the one come from. An activation whose token xic did not give
//! or no longer honours moves no focus: it is a window asking.

mod client;

use client::{Shell, TestClient, Window, screen};
use wire::proto::xdg_toplevel::state;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const LOGO: u32 = 0x40;
const SHIFT: u32 = 0x01;
/// The number row's 2.
const TWO: u32 = 3;

/// Windows of one client, the last opened focused.
struct Desk {
    server: EventLoop,
    c: TestClient,
    s: Shell,
    activation: u32,
    windows: Vec<Window>,
    closed: Vec<usize>,
}

fn desk(count: usize) -> Desk {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let activation = c.bound("xdg_activation_v1");
    let windows = (0..count).map(|_| c.open_window(&mut server, s)).collect();
    c.roundtrip(&mut server);
    Desk {
        server,
        c,
        s,
        activation,
        windows,
        closed: Vec::new(),
    }
}

impl Desk {
    /// Window `at` asks with a token that is worth nothing.
    fn asks(&mut self, at: usize) {
        let surface = self.windows[at].surface;
        self.c.activate(self.activation, "xic-refused", surface);
        self.c.roundtrip(&mut self.server);
    }

    fn chord(&mut self, mask: u32, code: u32) {
        for event in [
            Event::Modifiers(mask),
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
            self.server.input(Input::Backend(event));
        }
        self.c.roundtrip(&mut self.server);
    }

    fn close(&mut self, at: usize) {
        self.c.destroy_toplevel(self.windows[at]);
        self.c.roundtrip(&mut self.server);
        self.closed.push(at);
    }

    fn jump(&mut self) {
        self.chord(LOGO, key::U);
    }

    /// Which windows are told they are the active one.
    fn active(&self) -> Vec<usize> {
        let windows = self.windows.iter().enumerate();
        let open = windows.filter(|(at, _)| !self.closed.contains(at));
        let active = open.filter(|(_, w)| self.c.has_state(**w, state::ACTIVATED));
        active.map(|(at, _)| at).collect()
    }
}

#[test]
fn accepts_asking_windows_oldest_first_and_then_the_way_back() {
    let mut desk = desk(3);
    desk.asks(0);
    desk.asks(1);
    // Asking again keeps its place.
    desk.asks(0);
    assert_eq!(desk.active(), [2], "asking moves no focus");
    for wanted in [0, 1, 2, 2] {
        desk.jump();
        assert_eq!(desk.active(), [wanted]);
    }
}

#[test]
fn rejects_a_focused_asker_and_a_closed_one() {
    let mut desk = desk(3);
    desk.asks(2);
    desk.asks(0);
    let first = desk.windows[0];
    desk.c.destroy_toplevel(first);
    desk.c.roundtrip(&mut desk.server);
    desk.jump();
    assert_eq!(desk.active(), [2]);
}

#[test]
fn rejects_a_window_looked_at_since_it_asked() {
    let mut desk = desk(3);
    desk.asks(1);
    desk.chord(LOGO, key::H);
    desk.chord(LOGO, key::L);
    desk.jump();
    assert_eq!(desk.active(), [2]);
}

#[test]
fn a_jump_after_going_elsewhere_comes_back_to_there() {
    let mut desk = desk(3);
    desk.asks(0);
    desk.jump();
    desk.chord(LOGO, key::L);
    assert_eq!(desk.active(), [1]);
    desk.asks(0);
    desk.jump();
    assert_eq!(desk.active(), [0]);
    desk.jump();
    assert_eq!(desk.active(), [1]);
}

#[test]
fn accepts_one_in_the_scratchpad_and_one_on_another_workspace() {
    let mut desk = desk(2);
    desk.chord(LOGO | SHIFT, key::S);
    desk.chord(LOGO, TWO);
    assert!(desk.active().is_empty(), "{:?}", desk.active());
    desk.asks(1);
    desk.asks(0);
    desk.jump();
    assert_eq!(desk.active(), [1]);
    desk.jump();
    assert_eq!(desk.active(), [0]);
}

#[test]
fn rejects_the_key_while_nothing_asked() {
    let mut desk = desk(2);
    desk.c.keyboard(desk.s);
    desk.c.roundtrip(&mut desk.server);
    desk.jump();
    assert_eq!(desk.active(), [1]);
    let heard = desk.c.seen.iter();
    let keys = heard.filter(|e| matches!(e, client::Seen::Key { .. }));
    assert_eq!(keys.count(), 0, "the key is xic's");
}

#[test]
fn accepts_the_cursor_going_along_there_and_back() {
    let mut desk = desk(3);
    desk.server
        .input(Input::Backend(Event::Pointer { x: 1, y: 1 }));
    desk.asks(0);
    for wanted in [0, 2] {
        desk.jump();
        assert_eq!(desk.active(), [wanted]);
        let shown = desk.server.desktop();
        let focus = shown.layout().focus().expect("a focus");
        let area = shown.layout().resting(focus).expect("in sight");
        let at = shown.pointer().expect("a pointer");
        assert_eq!(
            (at.x, at.y),
            (area.loc.x + area.size.w / 2, area.loc.y + area.size.h / 2)
        );
    }
}

#[test]
fn accepts_the_way_back_after_an_answered_window_closes() {
    let mut desk = desk(5);
    desk.asks(0);
    desk.asks(2);
    desk.jump();
    desk.close(0);
    for wanted in [2, 4] {
        desk.jump();
        assert_eq!(desk.active(), [wanted]);
    }
}

#[test]
fn rejects_taking_the_first_asker_for_the_start_where_there_was_none() {
    let mut desk = desk(2);
    desk.chord(LOGO, TWO);
    desk.asks(0);
    desk.asks(1);
    for wanted in [0, 1, 1] {
        desk.jump();
        assert_eq!(desk.active(), [wanted]);
    }
}

#[test]
fn rejects_the_way_back_once_the_user_went_elsewhere() {
    let mut desk = desk(4);
    desk.asks(0);
    desk.jump();
    desk.chord(LOGO, key::L);
    desk.jump();
    assert_eq!(desk.active(), [1]);
    // Nor after coming back to where the jump went.
    desk.chord(LOGO, key::H);
    desk.jump();
    assert_eq!(desk.active(), [0]);
}
