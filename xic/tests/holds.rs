//! Pointer locks and confinements, relative motion and inhibited shortcuts.

mod client;

use client::{Seen, Shell, TestClient, pool_file, screen, settle};
use wire::proto::zwp_keyboard_shortcuts_inhibit_manager_v1 as inhibits;
use wire::proto::zwp_pointer_constraints_v1 as constraints;
use wire::proto::{wl_subsurface, wl_surface};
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

/// A game that hitches for a second under an 8 kHz mouse: nothing of it is
/// merged or dropped, and the game is not taken for dead.
#[test]
fn a_client_that_stops_reading_for_a_second_still_gets_every_motion() {
    const SECOND: u64 = 8000;
    let (mut server, mut a) = setup();
    a.c.relative(a.pointer);
    a.c.roundtrip(&mut server);
    a.c.seen.clear();
    for i in 0..SECOND {
        server.input(Input::Backend(Event::Relative(Motion {
            time: 1_000_000 + 125 * i,
            by: [256, 0],
            raw: [256, 0],
        })));
        // What the loop does between reads of the mouse: writes what it can.
        settle(&mut server);
    }
    a.c.roundtrip(&mut server);
    let heard = a.c.seen.iter().filter(|e| matches!(e, Seen::Relative(_)));
    assert_eq!(heard.count() as u64, SECOND);
}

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

const A: u32 = 30;

#[test]
fn an_inhibiting_client_gets_plain_keys_but_never_mod_or_media_ones_or_the_exit() {
    let (mut server, mut a) = setup();
    let [_, inhibitor] = a.c.inhibit(a.s, a.surface);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, inhibitor), [true]);
    modified(&mut server, &mut a, 0, A);
    assert_eq!(keys(&a), 2);
    for (mask, code) in [(LOGO, key::H), (LOGO, key::ESC), (0, key::VOLUME_UP)] {
        modified(&mut server, &mut a, mask, code);
        assert_eq!(keys(&a), 2, "{mask:x} {code}");
    }
    modified(&mut server, &mut a, CTRL_ALT, key::BACKSPACE);
    assert!(server.desktop().wants_to_quit());
}

#[test]
fn an_inhibitor_on_an_unfocused_surface_stays_inactive_and_a_second_is_an_error() {
    let (mut server, mut a) = setup();
    let other = a.c.surface(a.s.graphics);
    let [_, idle] = a.c.inhibit(a.s, other);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, idle), []);
    let [manager, _] = a.c.inhibit(a.s, other);
    a.c.pump(&mut server);
    let code = inhibits::error::ALREADY_INHIBITED;
    assert_eq!(a.c.error(), Some((manager, code)));
}

#[test]
fn a_mod_bind_frees_a_locked_or_confined_pointer_even_while_inhibited() {
    for lock in [true, false] {
        let (mut server, mut a) = setup();
        let [_, held] = a.c.constrain(lock, a.surface, a.pointer, false);
        a.c.inhibit(a.s, a.surface);
        a.c.roundtrip(&mut server);
        assert_eq!(holds(&a, held), [true]);
        // Mod+F keeps the keyboard where it is: the bind alone frees it.
        modified(&mut server, &mut a, LOGO, key::F);
        assert_eq!(holds(&a, held), [true, false], "lock: {lock}");
        // It is not taken back while the pointer stays.
        point(&mut server, &mut a, AT + 30, AT + 30);
        assert_eq!(motions(&a).last(), Some(&(30, 30)));
        assert_eq!(holds(&a, held), [true, false]);
        // Until the user clicks there.
        click(&mut server, &mut a);
        assert_eq!(holds(&a, held), [true, false, true]);
        modified(&mut server, &mut a, LOGO, key::F);
        send(&mut server, &mut a, Event::PointerLeft);
        point(&mut server, &mut a, AT + 10, AT + 10);
        assert_eq!(holds(&a, held), [true, false, true, false, true]);
    }
}

fn click(server: &mut EventLoop, one: &mut One) {
    for pressed in [true, false] {
        let code = 0x110;
        send(server, one, Event::Button { code, pressed });
    }
}

/// Binds that leave pointer and keyboard where they are, and ones that take
/// the keyboard away and give it back.
#[test]
fn asking_anew_never_undoes_a_mod_bind_until_a_click_or_the_pointer_comes_back() {
    for (lock, once) in [(true, false), (true, true), (false, false), (false, true)] {
        let (mut server, mut a) = setup();
        let [_, first] = a.c.constrain(lock, a.surface, a.pointer, once);
        a.c.roundtrip(&mut server);
        modified(&mut server, &mut a, LOGO, key::DIGIT_1);
        assert_eq!(holds(&a, first), [true, false]);
        a.c.unconstrain(lock, first);
        a.c.roundtrip(&mut server);
        // Something else takes the freed id: the new one is another.
        a.c.region(a.s.graphics);
        a.c.seen.retain(|e| !matches!(e, Seen::Hold(..)));
        let [_, second] = a.c.constrain(lock, a.surface, a.pointer, once);
        a.c.roundtrip(&mut server);
        point(&mut server, &mut a, AT + 20, AT + 20);
        assert_eq!(holds(&a, second), [], "lock {lock}, once {once}");
        click(&mut server, &mut a);
        assert_eq!(holds(&a, second), [true], "lock {lock}, once {once}");
        modified(&mut server, &mut a, LOGO, key::DIGIT_1);
        send(&mut server, &mut a, Event::PointerLeft);
        a.c.unconstrain(lock, second);
        a.c.roundtrip(&mut server);
        a.c.seen.retain(|e| !matches!(e, Seen::Hold(..)));
        let [_, third] = a.c.constrain(lock, a.surface, a.pointer, once);
        point(&mut server, &mut a, AT + 10, AT + 10);
        assert_eq!(holds(&a, third), [true], "lock {lock}, once {once}");
    }
}

#[test]
fn plain_and_media_keys_leave_a_lock_in_place() {
    let (mut server, mut a) = setup();
    let [_, lock] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    modified(&mut server, &mut a, 0, A);
    modified(&mut server, &mut a, 0, key::VOLUME_UP);
    assert_eq!(holds(&a, lock), [true]);
}

#[test]
fn mod_l_moves_the_focus_on_and_frees_the_pointer() {
    let (mut server, mut a) = setup();
    let b = open(&mut server);
    // The older window is the left one: coming back onto it focuses it.
    point(&mut server, &mut a, 1290, AT + 10);
    point(&mut server, &mut a, AT + 10, AT + 10);
    let [_, lock] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    assert_eq!(holds(&a, lock), [true]);
    let focused = server.desktop().layout().focus();
    modified(&mut server, &mut a, LOGO, key::L);
    assert_eq!(holds(&a, lock), [true, false]);
    assert_ne!(server.desktop().layout().focus(), focused);
    drop(b);
}

#[test]
fn a_surface_made_under_the_pointer_does_not_undo_a_mod_bind() {
    let (mut server, mut a) = setup();
    let [_, first] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    modified(&mut server, &mut a, LOGO, key::DIGIT_1);
    assert_eq!(holds(&a, first), [true, false]);
    // A subsurface of its own, in front of the surface that was freed.
    let child = a.c.surface(a.s.graphics);
    let link = a.c.subsurface(a.s.graphics, child, a.surface);
    a.c.send(|out| wl_subsurface::req::set_desync(out, link));
    let pool = a.c.pool(a.s.graphics, pool_file(40_000), 40_000);
    let buffer = a.c.buffer_in(pool, [0, 100, 100, 400], 1);
    a.c.attach(child, Some(buffer));
    a.c.commit(child);
    a.c.commit(a.surface);
    let [_, second] = a.c.constrain(true, child, a.pointer, false);
    a.c.roundtrip(&mut server);
    point(&mut server, &mut a, AT + 20, AT + 20);
    let entered =
        a.c.seen
            .iter()
            .any(|e| matches!(e, Seen::Pointed { surface, .. } if *surface == child));
    assert!(entered, "the pointer is on the new surface: {:?}", a.c.seen);
    assert_eq!(holds(&a, second), []);
    click(&mut server, &mut a);
    assert_eq!(holds(&a, second), [true]);
}

#[test]
fn another_clients_surface_under_the_pointer_may_hold_it_after_a_mod_bind() {
    let (mut server, mut a) = setup();
    let mut b = open(&mut server);
    point(&mut server, &mut a, 1290, AT + 10);
    point(&mut server, &mut a, AT + 10, AT + 10);
    let [_, first] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    modified(&mut server, &mut a, LOGO, key::DIGIT_1);
    assert_eq!(holds(&a, first), [true, false]);
    // The pointer goes over to the other window.
    let [_, theirs] = b.c.constrain(true, b.surface, b.pointer, false);
    b.c.roundtrip(&mut server);
    point(&mut server, &mut b, 1290, AT + 10);
    modified(&mut server, &mut b, 0, A);
    assert_eq!(holds(&b, theirs), [true]);
}

/// A buffer for the surface, `side` square.
fn resize(a: &mut One, side: i32) {
    let length = side * side * 4;
    let pool = a.c.pool(a.s.graphics, pool_file(length as u64), length);
    let buffer = a.c.buffer_in(pool, [0, side, side, side * 4], 1);
    a.c.attach(a.surface, Some(buffer));
    a.c.commit(a.surface);
}

/// Takes the surface from under the pointer, or gives it back, in a way of
/// the client's own.
fn hide(server: &mut EventLoop, a: &mut One, by_region: bool, hidden: bool) {
    if by_region {
        let empty = hidden.then(|| a.c.region(a.s.graphics));
        a.c.send(|out| wl_surface::req::set_input_region(out, a.surface, empty));
        a.c.commit(a.surface);
    } else {
        resize(a, if hidden { 2 } else { 100 });
    }
    a.c.roundtrip(server);
}

/// What a client does to its surfaces is not the user leaving them: also
/// when the user happens to move meanwhile.
#[test]
fn a_surface_taken_from_under_the_pointer_and_put_back_does_not_undo_a_mod_bind() {
    for (by_region, moved) in [(true, false), (true, true), (false, false), (false, true)] {
        let (mut server, mut a) = setup();
        let [_, first] = a.c.constrain(true, a.surface, a.pointer, false);
        a.c.roundtrip(&mut server);
        modified(&mut server, &mut a, LOGO, key::DIGIT_1);
        assert_eq!(holds(&a, first), [true, false]);
        hide(&mut server, &mut a, by_region, true);
        if moved {
            point(&mut server, &mut a, AT + 12, AT + 12);
        }
        hide(&mut server, &mut a, by_region, false);
        a.c.unconstrain(true, first);
        a.c.roundtrip(&mut server);
        a.c.seen.retain(|e| !matches!(e, Seen::Hold(..)));
        let [_, second] = a.c.constrain(true, a.surface, a.pointer, false);
        a.c.roundtrip(&mut server);
        point(&mut server, &mut a, AT + 14, AT + 14);
        assert_eq!(holds(&a, second), [], "region {by_region}, moved {moved}");
        click(&mut server, &mut a);
        assert_eq!(holds(&a, second), [true]);
    }
}

#[test]
fn the_users_pointer_leaving_the_window_and_coming_back_lets_it_hold_again() {
    let (mut server, mut a) = setup();
    let [_, lock] = a.c.constrain(true, a.surface, a.pointer, false);
    a.c.roundtrip(&mut server);
    modified(&mut server, &mut a, LOGO, key::DIGIT_1);
    // Within the window's place, though off its small surface: not gone.
    point(&mut server, &mut a, AT + 500, AT + 500);
    point(&mut server, &mut a, AT + 10, AT + 10);
    assert_eq!(holds(&a, lock), [true, false]);
    // In the gap beside the window there is nothing of its.
    point(&mut server, &mut a, 1, AT + 10);
    point(&mut server, &mut a, AT + 10, AT + 10);
    assert_eq!(holds(&a, lock), [true, false, true]);
}
