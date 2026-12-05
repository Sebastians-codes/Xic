//! Popup grabs of layer surfaces, and between clients.

mod client;
mod menus;
mod panel;

use client::Seen;
use menus::*;
use xic::input::bindings::key;

#[test]
fn a_bars_menu_takes_the_keyboard_from_the_window_and_gives_it_back() {
    let (s, _, window) = windowed(screen().client("a"));
    let (s, shell, up) = bar(s.trusted_client("bar"), 0);
    let (mut s, serial) = click(s, 20, 10);
    let m = s.make(|server, c| menu(server, c, shell, On::Layer(up.layered), serial));
    s.expect_keyboard(&[(true, m.surface)])
        .client("a")
        .expect_keyboard(&[(false, window.surface)])
        .client("bar")
        .run(|c| close(c, m))
        .expect_keyboard(&[(false, m.surface)])
        .client("a")
        .run(|_| {})
        .expect_keyboard(&[(true, window.surface)]);
}

#[test]
fn a_menu_of_a_bar_with_the_keyboard_returns_it_to_the_bar() {
    let (s, _, _) = windowed(screen().client("a"));
    let (s, shell, up) = bar(s.trusted_client("bar"), ON_DEMAND);
    let (mut s, serial) = click(s, 20, 10);
    let m = s.make(|server, c| menu(server, c, shell, On::Layer(up.layered), serial));
    let s = s.expect_keyboard(&[(true, up.surface), (false, up.surface), (true, m.surface)]);
    // A click in the menu leaves the keyboard where it is.
    let (s, _) = click(s, 20, 50);
    s.check(|c| assert_eq!(done(c), []))
        .expect_keyboard(&[])
        .run(|c| close(c, m))
        .expect_keyboard(&[(false, m.surface), (true, up.surface)]);
}

#[test]
fn a_click_on_a_window_dismisses_a_bars_menu() {
    let (s, _, window) = windowed(screen().client("a"));
    let (s, shell, up) = bar(s.trusted_client("bar"), 0);
    let (mut s, serial) = click(s, 20, 10);
    let m = s.make(|server, c| menu(server, c, shell, On::Layer(up.layered), serial));
    let s = s.client("a");
    let mut s = s.expect_keyboard(&[(false, window.surface)]);
    s.current().seen.clear();
    let (s, _) = click(s, 80, 80);
    s.expect_keyboard(&[(true, window.surface)])
        .client("bar")
        .check(|c| assert_eq!(done(c), [m.popup]));
}

#[test]
fn another_clients_menu_is_ended_by_the_click_that_opens_the_next() {
    let (s, _, _) = windowed(screen().client("a"));
    let (s, theirs, up) = bar(s.trusted_client("bar"), 0);
    let (s, shell, window) = windowed(s.client("b"));
    let (mut s, serial) = click(s, 300, 100);
    let first = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    let (mut s, serial) = click(s.client("bar"), 20, 10);
    let second = s.make(|server, c| menu(server, c, theirs, On::Layer(up.layered), serial));
    s.check(|c| assert_eq!(done(c), []))
        .client("b")
        .run(|_| {})
        .check(|c| assert_eq!(done(c), [first.popup]))
        .client("bar")
        .run(|c| close(c, second))
        .client("b")
        .run(|_| {})
        .check(|c| {
            let last = c.seen.iter().rev().find_map(|e| match e {
                Seen::Entered { surface, .. } => Some(*surface),
                _ => None,
            });
            assert_eq!(last, Some(window.surface));
        });
}

/// The keyboard is still with a window while a bar's grab waits for its menu
/// to be mapped: a key there may ask for a menu, which ends the other.
#[test]
fn a_grab_while_another_client_holds_one_dismisses_that_chain() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (s, theirs, up) = bar(s.trusted_client("bar"), 0);
    let (mut s, serial) = click(s, 20, 10);
    let waiting = s.make(|server, c| {
        let m = popup(c, theirs, On::Layer(up.layered));
        grab(c, theirs, m, serial);
        c.roundtrip(server);
        m
    });
    let mut s = s
        .input(key_input(A, true))
        .input(key_input(A, false))
        .client("a");
    let serial = s.current().serial;
    let ours = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    s.expect_keyboard(&[(false, window.surface), (true, ours.surface)])
        .check(|c| assert_eq!(done(c), []))
        .client("bar")
        .run(|_| {})
        .check(|c| assert_eq!(done(c), [waiting.popup]));
}

/// A click stops counting once the user has turned to another client, even if
/// nothing has reached the clicked one since.
#[test]
fn a_click_the_user_left_by_keyboard_backs_no_grab() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (s, _, _) = windowed(s.client("b"));
    let (s, serial) = click(s.client("a"), 30, 30);
    let mut s = s
        .input(modifiers(LOGO))
        .input(key_input(key::RIGHT, true))
        .input(key_input(key::RIGHT, false))
        .input(modifiers(0))
        .client("b");
    s.current().seen.clear();
    let mut s = s.client("a");
    s.current().seen.clear();
    let late = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    s.check(|c| assert_eq!(done(c), [late.popup]))
        .expect_keyboard(&[])
        .client("b")
        .run(|_| {})
        // Still the one with the keyboard.
        .expect_keyboard(&[]);
}

/// Typing elsewhere leaves the click behind, also where the keyboard never
/// moved: it stayed with the window all along.
#[test]
fn a_click_the_user_typed_past_backs_no_grab() {
    let (s, _, _) = windowed(screen().client("a"));
    let (s, shell, up) = bar(s.trusted_client("bar"), 0);
    let (s, serial) = click(s, 20, 10);
    let mut s = s
        .input(key_input(A, true))
        .input(key_input(A, false))
        .client("bar");
    let late = s.make(|server, c| menu(server, c, shell, On::Layer(up.layered), serial));
    s.check(|c| assert_eq!(done(c), [late.popup]))
        .expect_keyboard(&[])
        .client("a")
        .run(|_| {})
        .check(|c| {
            let left = c.seen.iter().any(|e| matches!(e, Seen::Left { .. }));
            assert!(!left, "{:?}", c.seen);
        });
}

/// A key let go that was held before the click says nothing of the user
/// having turned away.
#[test]
fn a_release_of_a_key_held_through_the_click_leaves_it_good() {
    let (s, _, _) = windowed(screen().client("a"));
    let (s, shell, up) = bar(s.trusted_client("bar"), 0);
    let (s, serial) = click(s.input(key_input(A, true)), 20, 10);
    let mut s = s.input(key_input(A, false)).client("bar");
    let m = s.make(|server, c| menu(server, c, shell, On::Layer(up.layered), serial));
    s.check(|c| assert_eq!(done(c), []))
        .expect_keyboard(&[(true, m.surface)]);
}
