//! A popup grab holds focus following the mouse: only a click outside the
//! menu, or the keyboard, takes it away.

mod client;
mod menus;
mod panel;

use client::{Scenario, Shell, Window};
use menus::*;

/// Two windows of one client, the right one with the keyboard and a menu.
fn with_menu() -> (Scenario, Shell, Window, Window, Menu) {
    let (s, shell, left) = windowed(screen().client("a"));
    let (mut s, _) = click(s, 30, 30);
    let right = s.make(|server, c| open(server, c, shell));
    let (mut s, serial) = click(s, 300, 100);
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(right.xdg), serial));
    s.current().seen.clear();
    (s, shell, left, right, m)
}

#[test]
fn the_pointer_over_another_window_leaves_a_menu_and_the_keyboard_be() {
    let (s, _, left, right, m) = with_menu();
    let s = s
        .input(at(30, 30))
        .input(at(35, 35))
        .check(|c| assert_eq!(done(c), []))
        .expect_keyboard(&[]);
    // Gone, the menu holds nothing: the next move there takes the focus.
    s.run(|c| close(c, m))
        .expect_keyboard(&[(false, m.surface), (true, right.surface)])
        .input(at(36, 36))
        .expect_keyboard(&[(false, right.surface), (true, left.surface)]);
}

#[test]
fn a_click_on_another_window_dismisses_the_menu_and_brings_the_keyboard_there() {
    let (s, _, left, _, m) = with_menu();
    let (s, _) = click(s, 30, 30);
    s.check(|c| assert_eq!(done(c), [m.popup]))
        .expect_keyboard(&[(false, m.surface), (true, left.surface)]);
}

#[test]
fn a_bars_menu_holds_the_focus_of_the_window_behind_it_too() {
    let (s, shell, _) = windowed(screen().client("a"));
    let (mut s, _) = click(s, 30, 30);
    let right = s.make(|server, c| open(server, c, shell));
    // The pointer rests on it, so that the other is news.
    let s = s.input(at(300, 100));
    let (s, theirs, up) = bar(s.trusted_client("bar"), 0);
    let (mut s, serial) = click(s, 20, 10);
    let m = s.make(|server, c| menu(server, c, theirs, On::Layer(up.layered), serial));
    let mut s = s.input(at(60, 100)).client("a");
    s.current().seen.clear();
    // Back to the window that had it, not the one the pointer crossed.
    s.client("bar")
        .run(|c| close(c, m))
        .client("a")
        .run(|_| {})
        .expect_keyboard(&[(true, right.surface)]);
}
