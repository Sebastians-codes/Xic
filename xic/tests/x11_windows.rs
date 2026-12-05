//! A new X11 window waits a moment before it is taken into the layout, so
//! that one gone again at once never moves the others; others open at once.

mod client;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::xdg_toplevel;
use xic::config::X11_SETTLE;
use xic::event_loop::{EventLoop, Input};

const MOMENT: std::time::Duration = std::time::Duration::from_millis(1);

fn connect(server: &mut EventLoop) -> (TestClient, Shell) {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.roundtrip(server);
    (c, s)
}

/// A native program's window, and X11's satellite with nothing open.
fn beside_x11() -> (EventLoop, TestClient, TestClient, Shell) {
    let (server, native, _, x11, shell) = beside_x11_with();
    (server, native, x11, shell)
}

/// The same, with the native window.
fn beside_x11_with() -> (EventLoop, TestClient, Window, TestClient, Shell) {
    let mut server = screen();
    let (mut native, shell) = connect(&mut server);
    let window = native.open_window(&mut server, shell);
    native.roundtrip(&mut server);
    let (x11, shell) = connect(&mut server);
    server.stands_for_many(x11.id);
    (server, native, window, x11, shell)
}

fn open(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> Window {
    let window = c.open_window(server, s);
    c.roundtrip(server);
    window
}

fn pass(server: &mut EventLoop, by: std::time::Duration) {
    server.advance(by);
    server.input(Input::Due);
}

fn shown(server: &EventLoop) -> usize {
    server.desktop().client_windows().count()
}

#[test]
fn accepts_an_x11_window_into_the_layout_once_it_has_stayed_a_moment() {
    let (mut server, _native, mut x11, shell) = beside_x11();
    let before = server.desktop().layout().dump();
    open(&mut server, &mut x11, shell);
    pass(&mut server, X11_SETTLE - MOMENT);
    assert_eq!(server.desktop().layout().dump(), before);
    assert_eq!(shown(&server), 1);
    pass(&mut server, MOMENT);
    assert_eq!(shown(&server), 2);
    assert_eq!(
        server.desktop().deadline(),
        None,
        "nothing left to wait for"
    );
}

#[test]
fn rejects_an_x11_window_gone_within_the_moment_with_nothing_moved() {
    let (mut server, mut native, window, mut x11, shell) = beside_x11_with();
    native.roundtrip(&mut server);
    let (before, told) = (server.desktop().layout().dump(), native.told(window));
    // Gone by losing its picture, and by being destroyed.
    let first = open(&mut server, &mut x11, shell);
    x11.attach(first.surface, None);
    x11.commit(first.surface);
    x11.roundtrip(&mut server);
    let second = open(&mut server, &mut x11, shell);
    x11.destroy_toplevel(second);
    x11.roundtrip(&mut server);
    assert_eq!(server.desktop().deadline(), None);
    pass(&mut server, X11_SETTLE);
    assert_eq!(server.desktop().layout().dump(), before);
    // Its shape, and that it is the focused one, are as they were.
    native.roundtrip(&mut server);
    assert_eq!(native.told(window), told);
}

#[test]
fn an_x11_program_that_dies_within_the_moment_leaves_nothing_behind() {
    let (mut server, _native, mut x11, shell) = beside_x11();
    let before = server.desktop().layout().dump();
    open(&mut server, &mut x11, shell);
    let id = x11.id;
    drop(x11);
    server.input(Input::Gone(id));
    pass(&mut server, X11_SETTLE);
    assert_eq!(server.desktop().layout().dump(), before);
    assert_eq!(server.desktop().deadline(), None);
}

#[test]
fn an_x11_window_that_asks_for_the_screen_while_waiting_gets_it() {
    let (mut server, _native, mut x11, shell) = beside_x11();
    let window = open(&mut server, &mut x11, shell);
    x11.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, None));
    x11.roundtrip(&mut server);
    assert_eq!(shown(&server), 1);
    pass(&mut server, X11_SETTLE);
    x11.roundtrip(&mut server);
    assert!(x11.has_state(window, xdg_toplevel::state::FULLSCREEN));
}

#[test]
fn a_window_of_any_other_program_is_taken_in_at_once() {
    let (mut server, mut native, _x11, _) = beside_x11();
    let shell = native.shell();
    native.roundtrip(&mut server);
    open(&mut server, &mut native, shell);
    assert_eq!(shown(&server), 2);
}

#[test]
fn a_waiting_x11_window_has_the_keyboard_so_that_its_menu_can_be_a_popup() {
    let (mut server, _native, mut x11, shell) = beside_x11();
    x11.keyboard(shell);
    let window = open(&mut server, &mut x11, shell);
    let entered = x11
        .seen
        .iter()
        .any(|s| matches!(s, Seen::Entered { surface, .. } if *surface == window.surface));
    assert!(entered, "{:?}", x11.seen);
    assert_eq!(shown(&server), 1, "and is not in yet");
}
