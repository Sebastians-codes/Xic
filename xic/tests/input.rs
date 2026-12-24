//! Keys and the pointer reaching clients: what the binds take, what goes on,
//! and which surface gets it.

mod client;

use client::{Seen, Shell, TestClient, Window, pool_file, screen};
use wire::proto::{wl_keyboard, wl_pointer, wl_region, wl_subsurface, wl_surface};
use wire::proto::{xdg_popup, xdg_positioner, xdg_surface, xdg_wm_base};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::{Cursor, PING_TIMEOUT};

const LOGO: u32 = 0x40;
const A: u32 = 30;
const LEFT_BUTTON: u32 = 0x110;
/// A lone window starts at (4, 4) of the monitor.
const AT: i32 = 4;

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    (server, c, s)
}

fn send(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn tap(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        send(server, Event::Key { code, pressed });
    }
}

fn modifiers(server: &mut EventLoop, mask: u32) {
    send(server, Event::Modifiers(mask));
    let state = Event::ModifierState {
        depressed: mask,
        latched: 0,
        locked: 0,
        group: 0,
    };
    send(server, state);
}

/// A window whose surface is `w` by `h`.
fn window(server: &mut EventLoop, c: &mut TestClient, s: Shell, w: i32, h: i32) -> Window {
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let pool = c.pool(s.graphics, pool_file((w * h * 4) as u64), w * h * 4);
    let buffer = c.buffer_in(pool, [0, w, h, w * 4], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

fn typing() -> (EventLoop, TestClient, Window) {
    let (mut server, mut c, s) = setup();
    c.keyboard(s);
    let window = window(&mut server, &mut c, s, 100, 100);
    c.seen.clear();
    (server, c, window)
}

fn keys(c: &TestClient) -> Vec<&Seen> {
    let keys = c.seen.iter().filter(|e| matches!(e, Seen::Key { .. }));
    keys.collect()
}

#[test]
fn a_key_no_bind_uses_goes_to_the_focused_client() {
    let (mut server, mut c, _) = typing();
    tap(&mut server, A);
    c.roundtrip(&mut server);
    let key = |pressed| Seen::Key { key: A, pressed };
    assert_eq!(keys(&c), [&key(true), &key(false)]);
}

#[test]
fn a_bound_key_and_its_release_stay_with_xic() {
    let (mut server, mut c, _) = typing();
    modifiers(&mut server, LOGO);
    send(
        &mut server,
        Event::Key {
            code: key::H,
            pressed: true,
        },
    );
    // Mod let go first: the release is still the bind's.
    modifiers(&mut server, 0);
    send(
        &mut server,
        Event::Key {
            code: key::H,
            pressed: false,
        },
    );
    c.roundtrip(&mut server);
    assert_eq!(keys(&c), Vec::<&Seen>::new());
    assert!(c.seen.contains(&Seen::Modifiers([LOGO, 0, 0, 0])));
}

#[test]
fn losing_the_keyboard_releases_what_was_held() {
    let (mut server, mut c, _) = typing();
    send(
        &mut server,
        Event::Key {
            code: A,
            pressed: true,
        },
    );
    send(&mut server, Event::FocusLost);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Key {
        key: A,
        pressed: false
    }));
}

#[test]
fn a_key_held_as_the_picker_opens_is_released_once() {
    const PRINT: u32 = 99;
    const ESC: u32 = 1;
    for after_leaving in [false, true] {
        let (mut server, mut c, _) = typing();
        let held = |pressed| Event::Key { code: A, pressed };
        send(&mut server, held(true));
        tap(&mut server, PRINT);
        assert!(server.desktop().picking());
        if after_leaving {
            tap(&mut server, ESC);
        }
        send(&mut server, held(false));
        c.roundtrip(&mut server);
        let key = |pressed| Seen::Key { key: A, pressed };
        assert_eq!(keys(&c), [&key(true), &key(false)]);
    }
}

#[test]
fn a_key_past_the_most_held_is_neither_pressed_nor_released() {
    let (mut server, mut c, _) = typing();
    // Codes no keyboard has, so that no bind takes one.
    let codes = 600..700;
    for pressed in [true, false] {
        for code in codes.clone() {
            send(&mut server, Event::Key { code, pressed });
        }
    }
    c.roundtrip(&mut server);
    let count = |down| {
        let same = |e: &&&Seen| matches!(e, Seen::Key { pressed, .. } if *pressed == down);
        keys(&c).iter().filter(same).count()
    };
    assert!(count(true) < codes.len());
    assert_eq!(count(true), count(false));
}

#[test]
fn the_hosts_keymap_and_repeat_reach_keyboards_already_there() {
    let (mut server, mut c, _) = typing();
    server.input(Input::Keymap(pool_file(64), 64));
    send(
        &mut server,
        Event::RepeatInfo {
            rate: 40,
            delay: std::time::Duration::from_millis(200),
        },
    );
    c.roundtrip(&mut server);
    let format = wl_keyboard::keymap_format::XKB_V1;
    assert!(c.seen.contains(&Seen::Keymap { format, size: 64 }));
    assert!(c.seen.contains(&Seen::Repeat(40, 200)));
}

fn pointing(w: i32, h: i32) -> (EventLoop, TestClient, Shell, Window) {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    let window = window(&mut server, &mut c, s, w, h);
    c.seen.clear();
    (server, c, s, window)
}

fn point(server: &mut EventLoop, c: &mut TestClient, x: i32, y: i32) {
    send(server, Event::Pointer { x, y });
    c.roundtrip(server);
}

fn button(server: &mut EventLoop, c: &mut TestClient, pressed: bool) {
    send(
        server,
        Event::Button {
            code: LEFT_BUTTON,
            pressed,
        },
    );
    c.roundtrip(server);
}

#[test]
fn the_surface_under_the_pointer_gets_it_in_its_own_coordinates() {
    let (mut server, mut c, _, window) = pointing(100, 100);
    point(&mut server, &mut c, AT + 10, AT + 20);
    assert!(c.seen.contains(&Seen::Pointed {
        surface: window.surface,
        at: (10, 20)
    }));
    point(&mut server, &mut c, AT + 11, AT + 20);
    assert!(c.seen.contains(&Seen::Motion(11, 20)));
    button(&mut server, &mut c, true);
    button(&mut server, &mut c, false);
    let pressed = |s: &Seen| {
        matches!(
            s,
            Seen::Button {
                code: LEFT_BUTTON,
                pressed: true,
                ..
            }
        )
    };
    assert!(c.seen.iter().any(pressed));
    point(&mut server, &mut c, AT + 500, AT + 500);
    assert!(c.seen.contains(&Seen::Unpointed(window.surface)));
}

#[test]
fn a_pointer_bound_under_the_pointer_is_told_where_it_is() {
    let (mut server, mut c, s, window) = pointing(100, 100);
    point(&mut server, &mut c, AT + 10, AT + 20);
    let serial = c.pointer_serial;
    c.seen.clear();
    let late = c.pointer(s);
    c.roundtrip(&mut server);
    let entered = Seen::Pointed {
        surface: window.surface,
        at: (10, 20),
    };
    // Only the new one: the other has been there all along.
    assert_eq!(c.seen.iter().filter(|e| **e == entered).count(), 1);
    // One visit of the pointer, one serial: either pointer may set the cursor.
    assert_eq!(c.pointer_serial, serial);
    c.send(|out| wl_pointer::req::set_cursor(out, late, serial, None, 0, 0));
    c.roundtrip(&mut server);
    assert_eq!(server.server().shared.cursor, Cursor::Hidden);
}

#[test]
fn a_pointer_bound_elsewhere_is_told_nothing() {
    let (mut server, mut c, s, _) = pointing(100, 100);
    let mut other = TestClient::connect(&mut server);
    other.get_registry();
    other.roundtrip(&mut server);
    let theirs = other.shell();
    let pointed = |c: &TestClient| c.seen.iter().any(|e| matches!(e, Seen::Pointed { .. }));
    // Over no surface at all.
    point(&mut server, &mut c, AT + 500, AT + 500);
    c.seen.clear();
    c.pointer(s);
    c.roundtrip(&mut server);
    assert!(!pointed(&c));
    // Over another client's.
    point(&mut server, &mut c, AT + 10, AT + 10);
    other.pointer(theirs);
    other.roundtrip(&mut server);
    assert!(!pointed(&other));
}

#[test]
fn a_keyboard_bound_while_focused_is_told_of_the_focus() {
    let (mut server, mut c, s) = setup();
    let window = window(&mut server, &mut c, s, 100, 100);
    c.seen.clear();
    let late = c.keyboard(s);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Entered {
        keyboard: late,
        surface: window.surface
    }));
}

#[test]
fn a_held_button_keeps_the_pointer_with_its_surface() {
    let (mut server, mut c, _, window) = pointing(100, 100);
    point(&mut server, &mut c, AT + 10, AT + 10);
    button(&mut server, &mut c, true);
    point(&mut server, &mut c, AT + 500, AT + 10);
    assert!(c.seen.contains(&Seen::Motion(500, 10)));
    assert!(!c.seen.contains(&Seen::Unpointed(window.surface)));
    button(&mut server, &mut c, false);
    assert!(c.seen.contains(&Seen::Unpointed(window.surface)));
}

#[test]
fn a_button_that_cancels_the_picker_or_is_held_as_it_leaves_is_not_released() {
    const PRINT: u32 = 99;
    for (code, esc) in [(LEFT_BUTTON + 1, false), (LEFT_BUTTON, true)] {
        let (mut server, mut c, ..) = pointing(100, 100);
        point(&mut server, &mut c, AT + 10, AT + 10);
        tap(&mut server, PRINT);
        for pressed in [true, false] {
            send(&mut server, Event::Button { code, pressed });
            if esc {
                tap(&mut server, key::ESC);
            }
            assert!(!server.desktop().picking());
        }
        c.roundtrip(&mut server);
        assert!(!c.seen.iter().any(|e| matches!(e, Seen::Button { .. })));
    }
}

#[test]
fn an_input_region_lets_the_pointer_through() {
    let (mut server, mut c, s, window) = pointing(100, 100);
    let region = c.region(s.graphics);
    c.send(|out| wl_region::req::add(out, region, 0, 0, 50, 100));
    c.send(|out| wl_surface::req::set_input_region(out, window.surface, Some(region)));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    point(&mut server, &mut c, AT + 75, AT + 10);
    assert!(!c.seen.iter().any(|e| matches!(e, Seen::Pointed { .. })));
    point(&mut server, &mut c, AT + 25, AT + 10);
    assert!(c.seen.iter().any(|e| matches!(e, Seen::Pointed { .. })));
}

#[test]
fn a_subsurface_on_top_gets_the_pointer() {
    let (mut server, mut c, s, window) = pointing(100, 100);
    let child = c.surface(s.graphics);
    let sub = c.subsurface(s.graphics, child, window.surface);
    c.send(|out| wl_subsurface::req::set_position(out, sub, 40, 40));
    let buffer = c.buffer(s.graphics);
    c.attach(child, Some(buffer));
    c.commit(child);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    point(&mut server, &mut c, AT + 41, AT + 42);
    assert!(c.seen.contains(&Seen::Pointed {
        surface: child,
        at: (1, 2)
    }));
}

#[test]
fn a_scroll_goes_to_the_surface_unless_a_bind_takes_it() {
    let (mut server, mut c, _, _) = pointing(100, 100);
    point(&mut server, &mut c, AT + 10, AT + 10);
    let scroll = Event::Axis {
        horizontal: false,
        value: 2560,
        v120: 0,
        finger: false,
    };
    send(&mut server, scroll);
    c.roundtrip(&mut server);
    let seen = Seen::Axis {
        horizontal: false,
        value: 2560,
    };
    assert!(c.seen.contains(&seen));
    c.seen.clear();
    send(&mut server, Event::Modifiers(LOGO));
    send(&mut server, scroll);
    c.roundtrip(&mut server);
    assert!(!c.seen.contains(&seen));
}

/// A wheel's scroll says how far the wheel turned, which gamescope scrolls
/// by; any other scroll says nothing of it.
#[test]
fn a_wheels_scroll_is_counted_in_120ths_and_a_fingers_is_not() {
    let (mut server, mut c, _, _) = pointing(100, 100);
    point(&mut server, &mut c, AT + 10, AT + 10);
    for v120 in [120, 0] {
        c.seen.clear();
        let scroll = Event::Axis {
            horizontal: false,
            value: 3840,
            v120,
            finger: false,
        };
        send(&mut server, scroll);
        c.roundtrip(&mut server);
        let counted: Vec<_> = c
            .seen
            .iter()
            .filter(|e| matches!(e, Seen::Clicks(_)))
            .collect();
        match v120 {
            0 => assert!(counted.is_empty(), "{counted:?}"),
            _ => assert_eq!(counted, [&Seen::Clicks(v120)]),
        }
    }
}

#[test]
fn a_pointer_bound_before_version_8_is_told_no_turn_of_the_wheel() {
    let (mut server, mut c, s, _) = pointing(100, 100);
    c.get_registry();
    c.roundtrip(&mut server);
    let (name, _) = c.global("wl_seat").expect("a seat");
    let seat = c.bind(name, "wl_seat", 7);
    c.pointer(Shell { seat, ..s });
    c.roundtrip(&mut server);
    point(&mut server, &mut c, AT + 10, AT + 10);
    c.seen.clear();
    send(
        &mut server,
        Event::Axis {
            horizontal: false,
            value: 3840,
            v120: 120,
            finger: false,
        },
    );
    c.roundtrip(&mut server);
    let count = |wanted: fn(&Seen) -> bool| c.seen.iter().filter(|e| wanted(e)).count();
    assert_eq!(
        count(|e| matches!(e, Seen::Axis { .. })),
        2,
        "both pointers"
    );
    assert_eq!(count(|e| matches!(e, Seen::Clicks(_))), 1, "only the newer");
}

#[test]
fn a_menu_gets_the_pointer_and_a_click_elsewhere_dismisses_it() {
    let (mut server, mut c, s, window) = pointing(200, 200);
    // The click that asks for the menu.
    point(&mut server, &mut c, AT + 150, AT + 150);
    button(&mut server, &mut c, true);
    button(&mut server, &mut c, false);
    let serial = c.pointer_serial;
    let positioner = c.new_object(wire::proto::Iface::XdgPositioner);
    c.send(|out| xdg_wm_base::req::create_positioner(out, s.base, positioner));
    c.send(|out| xdg_positioner::req::set_size(out, positioner, 4, 4));
    c.send(|out| xdg_positioner::req::set_anchor_rect(out, positioner, 50, 50, 0, 0));
    c.send(|out| xdg_positioner::req::set_gravity(out, positioner, 8));
    let surface = c.surface(s.graphics);
    let xdg = c.xdg_surface(s, surface);
    let popup = c.new_object(wire::proto::Iface::XdgPopup);
    c.send(|out| xdg_surface::req::get_popup(out, xdg, popup, Some(window.xdg), positioner));
    c.send(|out| xdg_popup::req::grab(out, popup, s.seat, serial));
    c.commit(surface);
    c.pump(&mut server);
    c.acknowledge(xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(surface, Some(buffer));
    c.commit(surface);
    point(&mut server, &mut c, AT + 51, AT + 52);
    assert!(c.seen.contains(&Seen::Pointed {
        surface,
        at: (1, 2)
    }));
    button(&mut server, &mut c, true);
    button(&mut server, &mut c, false);
    assert!(!c.seen.contains(&Seen::PopupDone(popup)), "a click in it");
    point(&mut server, &mut c, AT + 150, AT + 150);
    button(&mut server, &mut c, true);
    assert!(c.seen.contains(&Seen::PopupDone(popup)));
}

#[test]
fn a_click_asks_after_the_client_and_silence_marks_it_hung() {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    window(&mut server, &mut c, s, 100, 100);
    // Focusing the window already asked: answer that.
    let answer = |server: &mut EventLoop, c: &mut TestClient| {
        let serial = c.seen.iter().rev().find_map(|e| match e {
            Seen::Ping(serial) => Some(*serial),
            _ => None,
        });
        if let Some(serial) = serial {
            c.send(|out| xdg_wm_base::req::pong(out, s.base, serial));
        }
        c.roundtrip(server);
    };
    point(&mut server, &mut c, AT + 10, AT + 10);
    button(&mut server, &mut c, true);
    button(&mut server, &mut c, false);
    assert!(server.sleep_limit().is_some(), "waiting for the answer");
    server.advance(PING_TIMEOUT);
    server.input(Input::Due);
    assert!(server.server().hung(c.id));
    assert_eq!(server.sleep_limit(), None, "no further wake");
    answer(&mut server, &mut c);
    assert!(!server.server().hung(c.id));
}
