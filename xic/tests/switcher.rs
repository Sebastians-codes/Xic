//! Alt+Tab, as the windows' clients see it: who gets the keyboard, what they
//! hear of the keys, and what becomes of a held pointer.

mod client;

use client::{Seen, Shell, TestClient, pool_file, screen};
use wire::proto::xdg_toplevel;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const TAB: u32 = 15;
const ALT: u32 = 56;
const MOD1: u32 = 0x08;

struct App {
    c: TestClient,
    s: Shell,
    pointer: u32,
    surface: u32,
}

fn open(server: &mut EventLoop) -> App {
    open_named(server, [None, None])
}

/// One that says its app id before mapping, or after, if at all.
fn open_named(server: &mut EventLoop, [before, after]: [Option<&str>; 2]) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.keyboard(s);
    let pointer = c.pointer(s);
    let window = c.unmapped(s);
    if let Some(id) = before {
        c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, id));
    }
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let pool = c.pool(s.graphics, pool_file(40_000), 40_000);
    let buffer = c.buffer_in(pool, [0, 100, 100, 400], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    if let Some(id) = after {
        c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, id));
        c.roundtrip(server);
    }
    App {
        c,
        s,
        pointer,
        surface: window.surface,
    }
}

/// `count` apps, the last one opened focused, and nothing yet heard.
fn apps(count: usize) -> (EventLoop, Vec<App>) {
    let mut server = screen();
    let mut apps: Vec<App> = (0..count).map(|_| open(&mut server)).collect();
    hear(&mut server, &mut apps);
    forget(&mut apps);
    (server, apps)
}

fn hear(server: &mut EventLoop, apps: &mut [App]) {
    for app in apps {
        app.c.roundtrip(server);
    }
}

fn forget(apps: &mut [App]) {
    for app in apps {
        app.c.seen.retain(|e| matches!(e, Seen::Global { .. }));
    }
}

fn send(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

/// A key as a backend gives it: with the modifiers after one of those.
fn press(server: &mut EventLoop, code: u32, pressed: bool) {
    send(server, Event::Key { code, pressed });
    if code == ALT {
        let depressed = if pressed { MOD1 } else { 0 };
        send(server, Event::Modifiers(depressed));
        send(
            server,
            Event::ModifierState {
                depressed,
                latched: 0,
                locked: 0,
                group: 0,
            },
        );
    }
}

fn tap(server: &mut EventLoop, code: u32) {
    press(server, code, true);
    press(server, code, false);
}

/// Alt down, Tab `tabs` times, Alt up.
fn alt_tab(server: &mut EventLoop, tabs: usize) {
    press(server, ALT, true);
    for _ in 0..tabs {
        tap(server, TAB);
    }
    press(server, ALT, false);
}

/// What an app heard of the keyboard: its coming (`Some(true)`), its going
/// (`Some(false)`) and keys.
#[derive(Debug, PartialEq)]
enum Heard {
    In,
    Out,
    Key(u32, bool),
}

fn heard(app: &App) -> Vec<Heard> {
    let said = app.c.seen.iter().filter_map(|e| match e {
        Seen::Entered { .. } => Some(Heard::In),
        Seen::Left { .. } => Some(Heard::Out),
        Seen::Key { key, pressed } => Some(Heard::Key(*key, *pressed)),
        _ => None,
    });
    said.collect()
}

#[test]
fn a_tap_goes_to_the_window_used_last_and_another_back() {
    let (mut server, mut a) = apps(2);
    alt_tab(&mut server, 1);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), [Heard::In]);
    assert_eq!(heard(&a[1]), [Heard::Key(ALT, true), Heard::Out]);
    forget(&mut a);
    alt_tab(&mut server, 1);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), [Heard::Key(ALT, true), Heard::Out]);
    assert_eq!(heard(&a[1]), [Heard::In]);
}

#[test]
fn windows_passed_over_hear_nothing() {
    let (mut server, mut a) = apps(3);
    alt_tab(&mut server, 2);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), [Heard::In]);
    assert_eq!(heard(&a[1]), []);
}

#[test]
fn a_lone_window_never_sees_alt_let_go() {
    let (mut server, mut a) = apps(1);
    alt_tab(&mut server, 1);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), [Heard::Key(ALT, true), Heard::Out, Heard::In]);
}

#[test]
fn escape_stays_and_still_shows_no_alt_let_go() {
    let (mut server, mut a) = apps(2);
    press(&mut server, ALT, true);
    tap(&mut server, TAB);
    tap(&mut server, key::ESC);
    press(&mut server, ALT, false);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), []);
    assert_eq!(heard(&a[1]), [Heard::Key(ALT, true), Heard::Out, Heard::In]);
}

#[test]
fn a_held_pointer_is_let_go_and_given_back_on_return() {
    let (mut server, mut a) = apps(2);
    // Onto the first one, which focus follows.
    send(&mut server, Event::Pointer { x: 100, y: 100 });
    hear(&mut server, &mut a);
    let (surface, pointer) = (a[0].surface, a[0].pointer);
    let [_, lock] = a[0].c.constrain(true, surface, pointer, false);
    hear(&mut server, &mut a);
    alt_tab(&mut server, 1);
    hear(&mut server, &mut a);
    alt_tab(&mut server, 1);
    hear(&mut server, &mut a);
    let held = a[0].c.seen.iter().filter_map(|e| match e {
        Seen::Hold(object, on) if *object == lock => Some(*on),
        _ => None,
    });
    assert_eq!(held.collect::<Vec<_>>(), [true, false, true]);
}

#[test]
fn a_window_inhibiting_shortcuts_does_not_keep_alt_tab() {
    let (mut server, mut a) = apps(2);
    let (s, surface) = (a[1].s, a[1].surface);
    a[1].c.inhibit(s, surface);
    hear(&mut server, &mut a);
    alt_tab(&mut server, 1);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]).last(), Some(&Heard::In));
}

#[test]
fn a_key_taken_while_choosing_reaches_no_client_even_let_go_after_alt() {
    let (mut server, mut a) = apps(2);
    press(&mut server, ALT, true);
    tap(&mut server, TAB);
    press(&mut server, 44, true);
    press(&mut server, ALT, false);
    press(&mut server, 44, false);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), [Heard::In]);
    assert_eq!(heard(&a[1]), [Heard::Key(ALT, true), Heard::Out]);
}

#[test]
fn alt_grave_groups_by_the_app_id_said_before_or_after_mapping() {
    let mut server = screen();
    let ids = [
        [Some("term"), None],
        [Some("web"), None],
        [None, Some("term")],
    ];
    let mut a: Vec<App> = ids.map(|id| open_named(&mut server, id)).into();
    hear(&mut server, &mut a);
    forget(&mut a);
    press(&mut server, ALT, true);
    tap(&mut server, key::GRAVE);
    press(&mut server, ALT, false);
    hear(&mut server, &mut a);
    assert_eq!(heard(&a[0]), [Heard::In]);
    assert_eq!(heard(&a[1]), []);
}
