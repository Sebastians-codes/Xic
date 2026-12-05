//! Popup grabs: the keyboard goes to the topmost grabbing popup, back down
//! the chain as popups go, and a grab no user action backs is refused.

mod client;
mod menus;
mod panel;

use client::Seen;
use menus::*;
use wire::proto::xdg_popup;
use xic::input::bindings::key;

#[test]
fn the_keyboard_follows_the_chain_up_and_back_down() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let first = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    let s = s.expect_keyboard(&[(false, window.surface), (true, first.surface)]);
    // A key reaches the client that has the popup, and a window with a menu
    // open stays the active one: it is told nothing.
    let s = s.input(key_input(A, true)).check(|c| {
        let told = c.seen.iter().any(|e| matches!(e, Seen::Shape { .. }));
        assert!(!told, "{:?}", c.seen);
        assert!(c.seen.contains(&Seen::Key {
            key: A,
            pressed: true
        }));
    });
    let mut s = s.input(key_input(A, false));
    let serial = s.current().serial;
    let second = s.make(|server, c| menu(server, c, shell, On::Xdg(first.xdg), serial));
    let s = s
        .expect_keyboard(&[(false, first.surface), (true, second.surface)])
        .run(|c| close(c, second))
        .expect_keyboard(&[(false, second.surface), (true, first.surface)])
        .run(|c| close(c, first))
        .expect_keyboard(&[(false, first.surface), (true, window.surface)]);
    s.expect_alive();
}

#[test]
fn a_popup_destroyed_with_its_surface_gives_the_keyboard_back() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    s.expect_keyboard(&[(false, window.surface), (true, m.surface)])
        .run(|c| destroy(c, m))
        // Nothing can be said of leaving a surface that is gone.
        .expect_keyboard(&[(true, window.surface)])
        .expect_alive();
}

#[test]
fn a_grab_takes_the_keyboard_only_once_its_popup_is_mapped() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let m = s.make(|server, c| {
        let m = popup(c, shell, On::Xdg(window.xdg));
        grab(c, shell, m, serial);
        c.roundtrip(server);
        m
    });
    let mut s = s.expect_keyboard(&[]);
    s.make(|server, c| map(server, c, shell, m));
    s.expect_keyboard(&[(false, window.surface), (true, m.surface)]);
}

#[test]
fn a_grab_naming_input_the_user_gave_is_granted() {
    let (s, shell, window) = windowed(screen().client("a"));
    let mut s = s.input(key_input(A, true)).input(key_input(A, false));
    let serial = s.current().serial;
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    s.check(|c| assert_eq!(done(c), []))
        .expect_keyboard(&[(false, window.surface), (true, m.surface)]);
}

#[test]
fn a_grab_naming_no_input_of_the_users_is_refused_at_once() {
    for serial in [0, 7, u32::MAX] {
        let (mut s, shell, window) = windowed(screen().client("a"));
        let m = s.make(|server, c| {
            let m = popup(c, shell, On::Xdg(window.xdg));
            grab(c, shell, m, serial);
            c.roundtrip(server);
            m
        });
        s.check(|c| assert_eq!(done(c), [m.popup], "serial {serial}"))
            .expect_keyboard(&[])
            .expect_alive();
    }
}

/// An old serial of its own is no longer good once the user has turned to
/// another client, so nothing in the background takes the keyboard or closes
/// the menus of others.
#[test]
fn a_grab_of_a_client_the_user_left_is_refused_and_leaves_other_menus_alone() {
    let (s, theirs, behind) = windowed(screen().client("b"));
    let (s, old) = click(s, 30, 30);
    let (s, shell, window) = windowed(s.client("a"));
    // The new window is to the right and has the keyboard.
    let (mut s, serial) = click(s, 300, 100);
    let ours = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    let mut s = s
        .expect_keyboard(&[(false, window.surface), (true, ours.surface)])
        .client("b");
    let refused = s.make(|server, c| {
        let m = popup(c, theirs, On::Xdg(behind.xdg));
        grab(c, theirs, m, old);
        c.roundtrip(server);
        m
    });
    s.check(|c| assert_eq!(done(c), [refused.popup]))
        .client("a")
        .check(|c| assert_eq!(done(c), []))
        .expect_keyboard(&[]);
}

#[test]
fn a_click_elsewhere_dismisses_the_chain_topmost_first_and_returns_the_keyboard() {
    // On another surface of the same client, and on nothing at all.
    for (x, y) in [(80, 80), (399, 299)] {
        let (s, shell, window) = windowed(screen().client("a"));
        let (mut s, serial) = click(s, 30, 30);
        let first = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
        let second = s.make(|server, c| menu(server, c, shell, On::Xdg(first.xdg), serial));
        let s = s.expect_keyboard(&[
            (false, window.surface),
            (true, first.surface),
            (false, first.surface),
            (true, second.surface),
        ]);
        let (s, _) = click(s, x, y);
        s.check(|c| assert_eq!(done(c), [second.popup, first.popup], "at {x},{y}"))
            .expect_keyboard(&[(false, second.surface), (true, window.surface)]);
    }
}

#[test]
fn a_bind_still_reaches_xic_and_moving_away_ends_the_grab() {
    let (s, shell, left) = windowed(screen().client("a"));
    let (mut s, _) = click(s, 30, 30);
    let right = s.make(|server, c| {
        let window = open(server, c, shell);
        c.seen.clear();
        window
    });
    let (mut s, serial) = click(s, 300, 100);
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(right.xdg), serial));
    s.expect_keyboard(&[(false, right.surface), (true, m.surface)])
        .input(modifiers(LOGO))
        .input(key_input(key::LEFT, true))
        .input(key_input(key::LEFT, false))
        .input(modifiers(0))
        .check(|c| {
            assert_eq!(done(c), [m.popup]);
            let kept = c.seen.iter().any(|e| matches!(e, Seen::Key { .. }));
            assert!(!kept, "the bind's key went to the client");
        })
        .expect_keyboard(&[(false, m.surface), (true, left.surface)]);
}

#[test]
fn a_press_on_a_window_without_the_keyboard_lets_its_grab_bring_it_there() {
    let (s, shell, first) = windowed(screen().client("a"));
    let (mut s, _) = click(s, 30, 30);
    s.make(|server, c| {
        open(server, c, shell);
    });
    // The pointer rests on the first window while the keyboard goes right.
    let (s, _) = click(s, 30, 30);
    let mut s = s
        .input(modifiers(LOGO))
        .input(key_input(key::RIGHT, true))
        .input(key_input(key::RIGHT, false))
        .input(modifiers(0));
    s.current().seen.clear();
    let (mut s, serial) = click(s, 30, 30);
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(first.xdg), serial));
    s.check(|c| {
        assert_eq!(done(c), []);
        let last = c.seen.iter().rev().find_map(|e| match e {
            Seen::Entered { surface, .. } => Some(*surface),
            _ => None,
        });
        assert_eq!(last, Some(m.surface), "{:?}", c.seen);
    });
}

#[test]
fn a_grab_on_a_popup_without_one_is_an_error_and_on_a_dismissed_one_is_over_at_once() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let plain = s.make(|server, c| {
        let m = popup(c, shell, On::Xdg(window.xdg));
        map(server, c, shell, m);
        m
    });
    s.run(|c| {
        let m = popup(c, shell, On::Xdg(plain.xdg));
        grab(c, shell, m, serial);
    })
    .expect_error(xdg_popup::error::INVALID_GRAB);

    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let first = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    let (mut s, serial) = click(s, 80, 80);
    s.current().seen.clear();
    let late = s.make(|server, c| menu(server, c, shell, On::Xdg(first.xdg), serial));
    s.check(|c| assert_eq!(done(c), [late.popup]))
        .expect_keyboard(&[])
        .expect_alive();
}

#[test]
fn a_new_keyboard_during_a_grab_is_told_of_the_popup() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    let mut s = s.expect_keyboard(&[(false, window.surface), (true, m.surface)]);
    s.make(|server, c| {
        c.keyboard(shell);
        c.roundtrip(server);
    });
    s.expect_keyboard(&[(true, m.surface)]);
}

#[test]
fn locking_the_screen_ends_a_grab_and_none_is_taken_while_it_is_locked() {
    let (s, shell, window) = windowed(screen().client("a"));
    let (mut s, serial) = click(s, 30, 30);
    let m = s.make(|server, c| menu(server, c, shell, On::Xdg(window.xdg), serial));
    let mut s = s.trusted_client("locker");
    s.make(|server, c| {
        let manager = c.bound("ext_session_lock_manager_v1");
        c.lock(manager);
        c.roundtrip(server);
    });
    let mut s = s
        .client("a")
        .run(|_| {})
        .check(|c| assert_eq!(done(c), [m.popup]));
    let late = s.make(|server, c| {
        let late = popup(c, shell, On::Xdg(window.xdg));
        grab(c, shell, late, serial);
        c.roundtrip(server);
        late
    });
    s.check(|c| assert_eq!(done(c), [m.popup, late.popup]))
        .expect_alive();
}
