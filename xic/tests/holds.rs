//! Pointer locks and confinements, relative motion and inhibited shortcuts.

mod client;

use client::{Seen, Shell, TestClient, pool_file, screen};
use wire::proto::zwp_keyboard_shortcuts_inhibit_manager_v1 as inhibits;
use wire::proto::zwp_pointer_constraints_v1 as constraints;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::Motion;

const LOGO: u32 = 0x40;
const CTRL_ALT: u32 = 0x0c;
/// A lone window starts at (4, 4); the surface is 100 square.
const AT: i32 = 4;

struct One {
    c: TestClient,
    s: Shell,
    pointer: u32,
    surface: u32,
}

fn open(server: &mut EventLoop) -> One {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.keyboard(s);
    let pointer = c.pointer(s);
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let pool = c.pool(s.graphics, pool_file(40_000), 40_000);
    let buffer = c.buffer_in(pool, [0, 100, 100, 400], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    One {
        c,
        s,
        pointer,
        surface: window.surface,
    }
}

fn send(server: &mut EventLoop, one: &mut One, event: Event) {
    server.input(Input::Backend(event));
    one.c.roundtrip(server);
}

fn point(server: &mut EventLoop, one: &mut One, x: i32, y: i32) {
    send(server, one, Event::Pointer { x, y });
}

fn setup() -> (EventLoop, One) {
    let mut server = screen();
    let mut one = open(&mut server);
    point(&mut server, &mut one, AT + 10, AT + 10);
    // The globals are still needed.
    one.c.seen.retain(|e| matches!(e, Seen::Global { .. }));
    (server, one)
}

fn holds(one: &One, object: u32) -> Vec<bool> {
    let said = one.c.seen.iter().filter_map(|e| match e {
        Seen::Hold(o, on) if *o == object => Some(*on),
        _ => None,
    });
    said.collect()
}

fn motions(one: &One) -> Vec<(i32, i32)> {
    let moved = one.c.seen.iter().filter_map(|e| match e {
        Seen::Motion(x, y) => Some((*x, *y)),
        _ => None,
    });
    moved.collect()
}

#[test]
fn a_lock_under_the_pointer_takes_hold_and_stops_the_pointer() {
    let (mut server, mut a) = setup();
    let [_, lock] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, lock), [true]);
    point(&mut server, &mut a, AT + 50, AT + 50);
    assert_eq!(motions(&a), []);
    // Unlocking leaves the pointer where the client hinted.
    a.c.unlock_at(lock, a.surface, (70, 80));
    a.c.roundtrip(&mut server);
    assert_eq!(
        server.desktop().pointer().map(|p| (p.x, p.y)),
        Some((AT + 70, AT + 80))
    );
    point(&mut server, &mut a, AT + 20, AT + 20);
    assert_eq!(motions(&a).last(), Some(&(20, 20)));
}

#[test]
fn a_lock_away_from_the_pointer_waits_until_it_comes() {
    let (mut server, mut a) = setup();
    point(&mut server, &mut a, 600, 600);
    let [_, lock] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, lock), []);
    point(&mut server, &mut a, AT + 5, AT + 5);
    assert_eq!(holds(&a, lock), [true]);
}

#[test]
fn a_confined_pointer_stays_in_the_surface() {
    let (mut server, mut a) = setup();
    let [_, held] = a.c.constrain(false, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, held), [true]);
    point(&mut server, &mut a, 900, AT + 30);
    assert_eq!(motions(&a).last(), Some(&(99, 30)));
}

#[test]
fn a_one_off_that_lost_the_pointer_does_not_come_back_and_a_kept_one_does() {
    for (once, again) in [(true, vec![true, false]), (false, vec![true, false, true])] {
        let (mut server, mut a) = setup();
        let [_, lock] = a.c.constrain(true, a.surface, a.pointer, once);
        a.c.roundtrip(&mut server);
        // The host's pointer leaves the window, lock or not.
        send(&mut server, &mut a, Event::PointerLeft);
        point(&mut server, &mut a, AT + 10, AT + 10);
        assert_eq!(holds(&a, lock), again, "once: {once}");
    }
}

#[test]
fn a_surface_takes_one_constraint_and_a_second_is_an_error() {
    let (mut server, mut a) = setup();
    a.c.constrain(true, a.surface, a.pointer, false);
    let [manager, _] = a.c.constrain(false, a.surface, a.pointer, false);
    a.c.pump(&mut server);
    let code = constraints::error::ALREADY_CONSTRAINED;
    assert_eq!(a.c.error(), Some((manager, code)));
}

const MOVED: Motion = Motion {
    time: 7,
    by: [512, -256],
    raw: [768, -256],
};

#[test]
fn relative_motion_reaches_only_the_client_under_the_pointer() {
    let (mut server, mut a) = setup();
    a.c.relative(a.pointer);
    let mut b = open(&mut server);
    b.c.relative(b.pointer);
    b.c.roundtrip(&mut server);
    point(&mut server, &mut a, AT + 10, AT + 10);
    server.input(Input::Backend(Event::Relative(MOVED)));
    a.c.roundtrip(&mut server);
    b.c.roundtrip(&mut server);
    let heard = Seen::Relative([512, -256, 768]);
    assert!(a.c.seen.contains(&heard), "{:?}", a.c.seen);
    assert!(!b.c.seen.contains(&heard));
}

fn modified(server: &mut EventLoop, one: &mut One, mask: u32, code: u32) {
    send(server, one, Event::Modifiers(mask));
    for pressed in [true, false] {
        send(server, one, Event::Key { code, pressed });
    }
    send(server, one, Event::Modifiers(0));
}

fn keys(one: &One) -> usize {
    let keys = one.c.seen.iter().filter(|e| matches!(e, Seen::Key { .. }));
    keys.count()
}

#[test]
fn an_inhibitor_on_the_focused_surface_gets_the_binds_keys_but_never_the_exit() {
    let (mut server, mut a) = setup();
    modified(&mut server, &mut a, LOGO, key::H);
    assert_eq!(keys(&a), 0, "a bind");
    let [_, inhibitor] = a.c.inhibit(a.s, a.surface);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, inhibitor), [true]);
    modified(&mut server, &mut a, LOGO, key::H);
    assert_eq!(keys(&a), 2);
    modified(&mut server, &mut a, CTRL_ALT, key::BACKSPACE);
    assert!(server.desktop().wants_to_quit());
}

#[test]
fn an_inhibitor_on_an_unfocused_surface_does_nothing_and_a_second_is_an_error() {
    let (mut server, mut a) = setup();
    let other = a.c.surface(a.s.graphics);
    let [_, idle] = a.c.inhibit(a.s, other);
    a.c.roundtrip(&mut server);
    modified(&mut server, &mut a, LOGO, key::H);
    assert_eq!((holds(&a, idle), keys(&a)), (vec![], 0));
    let [manager, _] = a.c.inhibit(a.s, other);
    a.c.pump(&mut server);
    let code = inhibits::error::ALREADY_INHIBITED;
    assert_eq!(a.c.error(), Some((manager, code)));
}

/// Locks and inhibits at once: a client holding all it can.
fn trapped() -> (EventLoop, One, u32, u32) {
    let (mut server, mut a) = setup();
    let [_, lock] = a.c.constrain(true, a.surface, a.pointer, false);
    let [_, inhibitor] = a.c.inhibit(a.s, a.surface);
    a.c.roundtrip(&mut server);
    assert_eq!(
        (holds(&a, lock), holds(&a, inhibitor)),
        (vec![true], vec![true])
    );
    (server, a, lock, inhibitor)
}

const LOGO_SHIFT: u32 = 0x41;

#[test]
fn the_escape_bind_frees_the_pointer_and_the_shortcuts_whatever_holds_them() {
    let (mut server, mut a, lock, inhibitor) = trapped();
    modified(&mut server, &mut a, LOGO_SHIFT, key::ESC);
    assert_eq!(holds(&a, lock), [true, false]);
    assert_eq!(holds(&a, inhibitor), [true, false]);
    // The pointer moves again, and is not taken back while it stays.
    point(&mut server, &mut a, AT + 30, AT + 30);
    assert_eq!(motions(&a).last(), Some(&(30, 30)));
    assert_eq!(holds(&a, lock), [true, false]);
    let before = keys(&a);
    modified(&mut server, &mut a, LOGO, key::H);
    assert_eq!(keys(&a), before, "the bind is xic's again");
    // Leaving and coming back lets the client lock again.
    send(&mut server, &mut a, Event::PointerLeft);
    point(&mut server, &mut a, AT + 10, AT + 10);
    assert_eq!(holds(&a, lock), [true, false, true]);
}

#[test]
fn every_other_bind_stays_with_a_client_that_inhibits() {
    let (mut server, mut a, lock, inhibitor) = trapped();
    for (mask, code) in [(LOGO, key::H), (LOGO, key::ESC), (LOGO_SHIFT, key::H)] {
        let before = keys(&a);
        modified(&mut server, &mut a, mask, code);
        assert_eq!(keys(&a), before + 2, "{mask:x} {code}");
    }
    assert_eq!(
        (holds(&a, lock), holds(&a, inhibitor)),
        (vec![true], vec![true])
    );
}

#[test]
fn a_lock_ends_when_the_keyboard_leaves_its_client() {
    let (mut server, mut a) = setup();
    let mut b = open(&mut server);
    // b's window is the newer and has the keyboard; the pointer goes to it.
    point(&mut server, &mut b, 1290, AT + 10);
    let [_, lock] = b.c.constrain(true, b.surface, b.pointer, false);
    b.c.roundtrip(&mut server);
    assert_eq!(holds(&b, lock), [true]);
    modified(&mut server, &mut a, LOGO, key::H);
    b.c.roundtrip(&mut server);
    assert_eq!(holds(&b, lock), [true, false]);
}
