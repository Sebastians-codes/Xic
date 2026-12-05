//! The selections for layer surfaces: whoever has the keyboard is offered
//! them, a launcher as much as a window.

mod client;
mod menus;
mod panel;

use client::{Scenario, Seen, Shell, TestClient};
use menus::*;
use wire::proto::{wl_data_device, zwp_primary_selection_device_v1 as primary_device};
use xic::event_loop::Input;
use xic::server::Board;

const EXCLUSIVE: u32 = 1;

/// The type of the latest offer a selection event named, if it named one.
fn offered(c: &TestClient, board: Board) -> Option<String> {
    let offer = c.seen.iter().rev().find_map(|e| match (board, e) {
        (Board::Clipboard, Seen::Selection(offer)) => Some(*offer),
        (Board::Primary, Seen::Primary(offer)) => Some(*offer),
        _ => None,
    })??;
    c.seen.iter().find_map(|e| match e {
        Seen::Offered { offer: of, kind } if *of == offer => Some(kind.clone()),
        _ => None,
    })
}

/// A window that has copied "clipboard" and selected "primary".
fn copied() -> Scenario {
    let (mut s, shell, _) = windowed(screen().client("a"));
    s.make(|server, c| {
        let [manager, device] = c.clipboard(shell);
        let [primary, pointer_device] = c.primary(shell);
        let source = c.source(manager, &["clipboard"]);
        let other = c.primary_source(primary, "primary");
        let serial = c.serial;
        c.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
        c.send(|out| primary_device::req::set_selection(out, pointer_device, Some(other), serial));
        c.roundtrip(server);
    });
    s
}

/// A launcher with its data devices, which it binds before it is mapped.
fn launcher(s: Scenario, interactivity: u32) -> (Scenario, Shell) {
    let mut s = s.trusted_client("bar");
    let shell = s.make(|server, c| {
        let shell = c.shell();
        c.clipboard(shell);
        c.primary(shell);
        c.roundtrip(server);
        shell
    });
    let (s, _, _) = bar(s, interactivity);
    (s, shell)
}

#[test]
fn a_layer_surface_with_the_keyboard_is_offered_both_selections() {
    let (s, _) = launcher(copied(), EXCLUSIVE);
    s.check(|c| {
        assert_eq!(offered(c, Board::Clipboard).as_deref(), Some("clipboard"));
        assert_eq!(offered(c, Board::Primary).as_deref(), Some("primary"));
    });
}

#[test]
fn one_the_user_clicks_to_type_into_is_offered_them_too() {
    let (s, _) = launcher(copied(), ON_DEMAND);
    let s = s.check(|c| assert_eq!(offered(c, Board::Clipboard), None));
    let (s, _) = click(s, 20, 10);
    s.check(|c| assert_eq!(offered(c, Board::Clipboard).as_deref(), Some("clipboard")));
}

#[test]
fn a_layer_surface_without_the_keyboard_is_offered_nothing() {
    let (s, _) = launcher(copied(), 0);
    let (s, _) = click(s, 20, 10);
    s.check(|c| {
        assert_eq!(offered(c, Board::Clipboard), None);
        assert_eq!(offered(c, Board::Primary), None);
    });
}

#[test]
fn a_device_made_while_a_layer_surface_has_the_keyboard_is_offered_the_selection() {
    let (s, _, _) = bar(copied().trusted_client("bar"), EXCLUSIVE);
    let mut s = s;
    s.make(|server, c| {
        let shell = c.shell();
        c.clipboard(shell);
        c.roundtrip(server);
    });
    s.check(|c| assert_eq!(offered(c, Board::Clipboard).as_deref(), Some("clipboard")));
}

#[test]
fn a_selection_changing_under_a_layer_surface_reaches_it() {
    let (s, _) = launcher(copied(), EXCLUSIVE);
    let types = Some(vec!["from the host".to_owned()]);
    let mut s = s;
    s.current().seen.clear();
    s.input(Input::HostSelection(Board::Clipboard, types))
        .check(|c| {
            let kind = offered(c, Board::Clipboard);
            assert_eq!(kind.as_deref(), Some("from the host"));
        });
}

/// What was copied, a password for one, is nothing a passer-by may paste at
/// the lock screen.
#[test]
fn the_locker_is_offered_nothing_and_the_window_is_offered_again_on_unlock() {
    let mut s = copied().trusted_client("locker");
    let (shell, lock) = s.make(|server, c| {
        let shell = c.shell();
        c.keyboard(shell);
        c.clipboard(shell);
        let manager = c.bound("ext_session_lock_manager_v1");
        let output = c.bound("wl_output");
        let lock = c.lock(manager);
        let surface = c.surface(shell.graphics);
        let cover = c.lock_surface(lock, surface, output);
        c.roundtrip(server);
        let (serial, size) = c.cover(cover);
        c.ack_cover(cover, serial);
        let buffer = c.painted(shell.graphics, size, 0);
        c.attach(surface, Some(buffer));
        c.commit(surface);
        c.roundtrip(server);
        (shell, lock)
    });
    // It has the keyboard, and neither a device of before nor of now, nor a
    // change, brings it a selection.
    s.make(|server, c| {
        c.primary(shell);
        c.roundtrip(server);
    });
    let types = Some(vec!["from the host".to_owned()]);
    let s = s
        .input(Input::HostSelection(Board::Clipboard, types))
        .check(|c| {
            assert!(c.seen.iter().any(|e| matches!(e, Seen::Entered { .. })));
            let any = |e: &Seen| matches!(e, Seen::Selection(_) | Seen::Primary(_));
            assert!(!c.seen.iter().any(any), "{:?}", c.seen);
        });
    let mut s = s.client("a");
    forget(s.current());
    s.client("locker")
        .input(Input::Frame)
        .run(|c| c.unlock(lock))
        .client("a")
        .run(|_| {})
        .check(|c| {
            let kind = offered(c, Board::Clipboard);
            assert_eq!(kind.as_deref(), Some("from the host"));
            assert_eq!(offered(c, Board::Primary).as_deref(), Some("primary"));
        });
}
