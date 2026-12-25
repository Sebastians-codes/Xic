//! The keyboard and a panel of the shell's that takes it on demand, as one the
//! user works beside: it has it as it opens, and from then on it goes as among
//! windows, with the mouse, a click or a key.

mod client;
mod menus;
mod panel;

use client::{Scenario, Shell, Window};
use menus::*;
use panel::{CORNER, WHITE};
use wire::proto::zwlr_layer_shell_v1::layer;
use wire::proto::{wl_data_device, wl_surface, xdg_surface, xdg_toplevel, zwlr_layer_surface_v1};
use xic::event_loop::Input;
use xic::input::bindings::key;

/// On the panel, and on the window beside and below it.
const PANEL: (i32, i32) = (20, 10);
const WINDOW: (i32, i32) = (50, 80);

/// A panel in the corner, mapped, of the client whose turn it is.
fn opened(s: &mut Scenario, shell: Shell, layer: u32) -> u32 {
    opened_with(s, shell, layer, ON_DEMAND).0
}

/// Such a panel with that wish for the keyboard: its surface, and what that
/// is as a panel.
fn opened_with(s: &mut Scenario, shell: Shell, layer: u32, keys: u32) -> (u32, u32) {
    s.make(|server, c| {
        let surface = c.surface(shell.graphics);
        let layers = c.bound("zwlr_layer_shell_v1");
        let layered = c.layer_surface(layers, surface, layer);
        c.anchor(layered, CORNER, (100, 30));
        c.interactivity(layered, keys);
        c.commit(surface);
        c.roundtrip(server);
        let (serial, size) = c.cover(layered);
        c.ack_layer(layered, serial);
        let buffer = c.painted(shell.graphics, size, WHITE);
        c.attach(surface, Some(buffer));
        c.commit(surface);
        c.roundtrip(server);
        (surface, layered)
    })
}

/// The client the panel is of, with a keyboard and a pointer.
fn shell(s: Scenario) -> (Scenario, Shell) {
    let mut s = s.trusted_client("shell");
    let shell = s.make(|server, c| {
        let shell = c.shell();
        c.keyboard(shell);
        c.pointer(shell);
        c.roundtrip(server);
        shell
    });
    (s, shell)
}

/// A window the pointer rests on, and a panel that came after it.
fn beside(layer: u32) -> (Scenario, Shell, Window, Shell, u32) {
    let (s, theirs, window) = windowed(screen().client("a"));
    let (mut s, shell) = shell(to(s, WINDOW));
    let panel = opened(&mut s, shell, layer);
    (s, theirs, window, shell, panel)
}

/// Two windows of "a", the second with the focus, and a panel.
fn beside_two() -> (Scenario, Window, Window, u32) {
    let (mut s, theirs, first) = windowed(screen().client("a"));
    let second = s.make(|server, c| open(server, c, theirs));
    let (mut s, shell) = shell(s);
    let panel = opened(&mut s, shell, layer::OVERLAY);
    let mut s = s.expect_keyboard(&[(true, panel)]).client("a");
    s.current().seen.clear();
    (s, first, second, panel)
}

fn to(s: Scenario, (x, y): (i32, i32)) -> Scenario {
    s.input(at(x, y))
}

#[test]
fn a_panel_has_the_keyboard_as_it_opens() {
    let (s, _, window, _, panel) = beside(layer::OVERLAY);
    let s = s.expect_keyboard(&[(true, panel)]);
    s.client("a").expect_keyboard(&[(false, window.surface)]);
}

/// A popup of the bar's that the user pins.
#[test]
fn a_panel_that_comes_to_be_one_to_work_beside_has_the_keyboard_from_then_on() {
    let (s, _, window) = windowed(screen().client("a"));
    let (mut s, shell) = shell(to(s, WINDOW));
    let (panel, layered) = opened_with(&mut s, shell, layer::TOP, 0);
    let turn = |s: Scenario, layer, keys| {
        s.run(|c| {
            c.layer(layered, layer);
            c.interactivity(layered, keys);
            c.commit(panel);
        })
    };
    let s = turn(s.expect_keyboard(&[]), layer::OVERLAY, ON_DEMAND);
    let s = to(to(s.expect_keyboard(&[(true, panel)]), PANEL), WINDOW);
    let s = s.expect_keyboard(&[(false, panel)]);
    // It is that already: what it draws takes nothing from the window.
    let s = turn(s, layer::OVERLAY, ON_DEMAND).expect_keyboard(&[]);
    // And pinned no more, with the keyboard on it.
    let s = to(s, PANEL).expect_keyboard(&[(true, panel)]);
    let s = turn(s, layer::TOP, 0).expect_keyboard(&[(false, panel)]);
    let [has, lost] = [true, false].map(|on| (on, window.surface));
    let s = s.client("a").run(|_| {});
    s.expect_keyboard(&[lost, has, lost, has]);
}

#[test]
fn a_mouse_that_moves_where_it_was_takes_nothing_from_it() {
    let (s, _, _, _, panel) = beside(layer::OVERLAY);
    let s = to(to(s, (52, 82)), (55, 85));
    s.expect_keyboard(&[(true, panel)]);
}

#[test]
fn the_keyboard_goes_with_the_mouse_from_a_panel_to_a_window_and_back() {
    let (s, _, window, _, panel) = beside(layer::OVERLAY);
    let s = to(s, PANEL).expect_keyboard(&[(true, panel)]);
    let s = to(s, WINDOW).expect_keyboard(&[(false, panel)]);
    let mut s = s.client("a");
    s = s.expect_keyboard(&[(false, window.surface), (true, window.surface)]);
    let s = to(s.client("shell"), PANEL).expect_keyboard(&[(true, panel)]);
    s.client("a").expect_keyboard(&[(false, window.surface)]);
}

#[test]
fn a_window_that_opens_has_the_keyboard_and_the_resting_mouse_leaves_it_there() {
    let (s, theirs, _, _, panel) = beside(layer::OVERLAY);
    let s = to(s, PANEL).expect_keyboard(&[(true, panel)]);
    let mut s = s.client("a");
    s.current().seen.clear();
    let new = s.make(|server, c| open(server, c, theirs));
    let s = s.expect_keyboard(&[(true, new.surface)]).client("shell");
    let s = to(s, (22, 12)).expect_keyboard(&[(false, panel)]);
    // A click there is a wish for it.
    click(s, 22, 12).0.expect_keyboard(&[(true, panel)]);
}

#[test]
fn a_key_that_goes_to_another_window_takes_the_keyboard_there() {
    let (s, first, _, panel) = beside_two();
    let s = s
        .input(modifiers(LOGO))
        .input(key_input(key::LEFT, true))
        .input(key_input(key::LEFT, false))
        .input(modifiers(0));
    let s = s.expect_keyboard(&[(true, first.surface)]);
    s.client("shell").expect_keyboard(&[(false, panel)]);
}

/// The soundboard, opened from xlip.
#[test]
fn a_panel_that_closes_gives_the_keyboard_back_to_the_one_before_it() {
    let gone = |s: Scenario, (surface, layered): (u32, u32)| {
        s.run(|c| {
            c.send(|out| zwlr_layer_surface_v1::req::destroy(out, layered));
            c.send(|out| wl_surface::req::destroy(out, surface));
        })
    };
    let (mut s, _, window, shell, panel) = beside(layer::OVERLAY);
    let over = opened_with(&mut s, shell, layer::OVERLAY, ON_DEMAND);
    let [first, second] = [panel, over.0];
    let s = s.expect_keyboard(&[(true, first), (false, first), (true, second)]);
    let mut s = gone(s, over).expect_keyboard(&[(true, first)]);
    // Not once the user turned to a window.
    let over = opened_with(&mut s, shell, layer::OVERLAY, ON_DEMAND);
    let s = to(to(s, PANEL), WINDOW);
    let s = s.expect_keyboard(&[(false, first), (true, over.0), (false, over.0)]);
    let s = gone(s, over).expect_keyboard(&[]).client("a");
    let [has, lost] = [true, false].map(|on| (on, window.surface));
    s.expect_keyboard(&[lost, has]);
}

/// Nobody turned to the window that is next.
#[test]
fn a_window_that_closes_leaves_the_keyboard_with_the_panel() {
    let (s, _, second, _) = beside_two();
    let s = s.run(|c| {
        c.send(|out| xdg_toplevel::req::destroy(out, second.toplevel));
        c.send(|out| xdg_surface::req::destroy(out, second.xdg));
        c.send(|out| wl_surface::req::destroy(out, second.surface));
    });
    s.client("shell").expect_keyboard(&[]);
}

/// A window told of the clipboard with a drag over it may take that for the
/// drag's end: foot 1.x does, and crashes.
#[test]
fn what_is_dragged_from_a_panel_leaves_it_the_keyboard_until_it_is_dropped() {
    let (s, _, window, shell, panel) = beside(layer::OVERLAY);
    let mut s = to(s, PANEL).input(press(true));
    s.make(|server, c| {
        let [manager, device] = c.clipboard(shell);
        let source = c.source(manager, &["text/uri-list"]);
        let serial = c.pointer_serial;
        c.send(|out| {
            wl_data_device::req::start_drag(out, device, Some(source), panel, None, serial)
        });
        c.roundtrip(server);
    });
    let s = to(to(s, WINDOW), (60, 90)).expect_keyboard(&[(true, panel)]);
    // Dropped there, it is that window the user is at, without another move.
    let s = s.input(press(false)).expect_keyboard(&[(false, panel)]);
    let s = s.client("a");
    let s = s.expect_keyboard(&[(false, window.surface), (true, window.surface)]);
    // And back at the panel, the panel.
    to(s.client("shell"), PANEL).expect_keyboard(&[(true, panel)]);
}

/// The shell's widgets on the desktop: only a click gives them keys.
#[test]
fn what_is_not_over_everything_gets_none_by_opening_or_by_the_mouse() {
    let (s, _, window, _, widget) = beside(layer::TOP);
    let s = to(s, PANEL).expect_keyboard(&[]);
    let s = click(s, PANEL.0, PANEL.1).0;
    let s = s.expect_keyboard(&[(true, widget)]);
    s.client("a").expect_keyboard(&[(false, window.surface)]);
}

#[test]
fn a_mouse_that_gives_no_focus_gives_none_here_and_a_click_does() {
    let (s, _, _, _, panel) = beside(layer::OVERLAY);
    let s = s.input(Input::Set {
        key: "focus-follows-mouse".into(),
        value: "off".into(),
    });
    let s = to(to(s, PANEL), WINDOW).expect_keyboard(&[(true, panel)]);
    let s = click(s, WINDOW.0, WINDOW.1).0;
    let s = s.expect_keyboard(&[(false, panel)]);
    to(s, PANEL).expect_keyboard(&[]);
}
