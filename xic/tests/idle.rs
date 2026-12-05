//! Hearing that the user does nothing, and surfaces that inhibit it.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const LOGO: u32 = 0x40;

struct One {
    c: TestClient,
    s: Shell,
    window: Window,
}

fn open(server: &mut EventLoop) -> One {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let window = c.open_window(server, s);
    c.roundtrip(server);
    One { c, s, window }
}

/// Time passes with nothing happening.
fn wait(server: &mut EventLoop, a: &mut One, millis: u64) {
    server.advance(Duration::from_millis(millis));
    server.turn(Some(Duration::ZERO)).unwrap();
    a.c.pump(server);
}

fn typed(server: &mut EventLoop, a: &mut One) {
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code: 30, pressed }));
    }
    a.c.pump(server);
}

/// What a notification said since the start: idle or not.
fn said(a: &One, notification: u32) -> Vec<bool> {
    let of = |s: &Seen| match s {
        Seen::Hold(o, idle) if *o == notification => Some(*idle),
        _ => None,
    };
    a.c.seen.iter().filter_map(of).collect()
}

#[test]
fn a_user_doing_nothing_is_told_of_after_the_time_asked_and_not_before() {
    let mut server = screen();
    let mut a = open(&mut server);
    let n = a.c.idle_after(a.s.seat, 1000, false);
    a.c.roundtrip(&mut server);
    wait(&mut server, &mut a, 999);
    assert_eq!(said(&a, n), []);
    wait(&mut server, &mut a, 1);
    assert_eq!(said(&a, n), [true]);
    assert_eq!(
        server.server().idle_deadline(),
        None,
        "nothing left to time"
    );
    typed(&mut server, &mut a);
    assert_eq!(said(&a, n), [true, false]);
    // Armed again: the loop sleeps no longer than that.
    assert_eq!(server.sleep_limit(), Some(Duration::from_secs(1)));
    // Input meanwhile starts the time over.
    wait(&mut server, &mut a, 600);
    server.input(Input::Backend(Event::Pointer { x: 9, y: 9 }));
    wait(&mut server, &mut a, 600);
    assert_eq!(said(&a, n), [true, false]);
    wait(&mut server, &mut a, 400);
    assert_eq!(said(&a, n), [true, false, true]);
}

/// Shorter times would tell a program the rhythm of typing it cannot see.
#[test]
fn a_time_under_a_second_is_taken_as_a_second_and_a_longer_one_as_asked() {
    for (asked, taken) in [
        (0, 1000),
        (1, 1000),
        (999, 1000),
        (1000, 1000),
        (1001, 1001),
    ] {
        for input_only in [false, true] {
            let mut server = screen();
            let mut a = open(&mut server);
            let n = a.c.idle_after(a.s.seat, asked, input_only);
            a.c.roundtrip(&mut server);
            wait(&mut server, &mut a, taken - 1);
            assert_eq!(said(&a, n), [], "{asked}");
            wait(&mut server, &mut a, 1);
            assert_eq!(said(&a, n), [true], "{asked}");
        }
    }
}

#[test]
fn an_inhibiting_surface_in_sight_holds_off_all_but_the_input_only_ones() {
    let mut server = screen();
    let mut a = open(&mut server);
    let held = a.c.inhibit_idling(a.window.surface);
    let heeding = a.c.idle_after(a.s.seat, 1000, false);
    let deaf = a.c.idle_after(a.s.seat, 1000, true);
    a.c.roundtrip(&mut server);
    wait(&mut server, &mut a, 5000);
    assert_eq!((said(&a, heeding), said(&a, deaf)), (vec![], vec![true]));
    assert_eq!(server.server().idle_deadline(), None);
    a.c.allow_idling(held);
    a.c.roundtrip(&mut server);
    // The time starts from the inhibitor's end.
    wait(&mut server, &mut a, 999);
    assert_eq!(said(&a, heeding), []);
    wait(&mut server, &mut a, 1);
    assert_eq!(said(&a, heeding), [true]);
}

#[test]
fn an_inhibitor_out_of_sight_holds_off_nothing() {
    let mut server = screen();
    let mut a = open(&mut server);
    // A surface that shows nothing, and a window on another workspace.
    let bare = a.c.surface(a.s.graphics);
    a.c.inhibit_idling(bare);
    a.c.inhibit_idling(a.window.surface);
    server.input(Input::Backend(Event::Modifiers(LOGO)));
    for pressed in [true, false] {
        let code = key::DIGIT_0;
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
    let n = a.c.idle_after(a.s.seat, 1000, false);
    a.c.roundtrip(&mut server);
    wait(&mut server, &mut a, 1000);
    assert_eq!(said(&a, n), [true]);
}

#[test]
fn an_inhibitor_made_when_already_idle_does_not_wake() {
    let mut server = screen();
    let mut a = open(&mut server);
    let n = a.c.idle_after(a.s.seat, 1000, false);
    a.c.roundtrip(&mut server);
    wait(&mut server, &mut a, 1000);
    a.c.inhibit_idling(a.window.surface);
    wait(&mut server, &mut a, 5000);
    assert_eq!(said(&a, n), [true]);
    typed(&mut server, &mut a);
    wait(&mut server, &mut a, 5000);
    assert_eq!(said(&a, n), [true, false], "it holds from now on");
}

#[test]
fn a_notification_needs_a_seat() {
    let mut server = screen();
    let mut a = open(&mut server);
    let manager = a.c.idle_after(a.window.surface, 100, false);
    a.c.pump(&mut server);
    assert!(a.c.error().is_some(), "{manager}");
}
