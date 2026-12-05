//! A monitor that is not at the layout's origin: what clients and the user
//! see and point at is in the monitor's own coordinates all the same.

mod client;
mod panel;

use client::{Seen, Shell, TestClient, Window};
use layout::{Point, Size};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

use panel::*;

const ORIGIN: Point = Point { x: 1920, y: 300 };

fn far() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    server.place_monitor(ORIGIN);
    let size = Size {
        w: SCREEN.0,
        h: SCREEN.1,
    };
    server.input(Input::Backend(Event::Resized(size)));
    server
}

/// A window painted white over its whole place.
fn painted(server: &mut EventLoop) -> (TestClient, Shell, Window) {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.pointer(s);
    let window = c.open_window(server, s);
    let at = window_at(server);
    let size = (at.size.w, at.size.h);
    let buffer = c.painted(s.graphics, size, WHITE);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    // Grown in, as these look at it whole.
    while server.desktop().animating() {
        server.advance(std::time::Duration::from_millis(16));
        server.frame();
    }
    c.roundtrip(server);
    c.seen.retain(|e| matches!(e, Seen::Global { .. }));
    (c, s, window)
}

#[test]
fn a_window_is_drawn_and_pointed_at_where_it_is_on_the_monitor() {
    let mut server = far();
    let (mut c, _, window) = painted(&mut server);
    // The layout places it among all monitors.
    let global = window_at(&server);
    assert_eq!(
        global.loc,
        Point {
            x: ORIGIN.x + 4,
            y: ORIGIN.y + 4
        }
    );
    assert_eq!(pixel(&mut server, 10, 10), WHITE);
    point(&mut server, 14, 24);
    c.roundtrip(&mut server);
    let seen = Seen::Pointed {
        surface: window.surface,
        at: (10, 20),
    };
    assert!(c.seen.contains(&seen), "{:?}", c.seen);
}

#[test]
fn focus_follows_the_mouse_across_such_a_monitor() {
    let mut server = far();
    let _first = painted(&mut server);
    let left = server.desktop().layout().focus();
    let _second = painted(&mut server);
    assert_ne!(server.desktop().layout().focus(), left);
    point(&mut server, 20, 20);
    assert_eq!(server.desktop().layout().focus(), left);
}

#[test]
fn clients_are_told_where_the_output_is() {
    let mut server = far();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    c.bound("wl_output");
    c.roundtrip(&mut server);
    let seen = Seen::Geometry(ORIGIN.x, ORIGIN.y);
    assert!(c.seen.contains(&seen), "{:?}", c.seen);
}

#[test]
fn a_bar_leaves_the_windows_what_is_under_it() {
    let mut server = far();
    let mut p = panel(&mut server);
    p.map(&mut server, bar(30));
    let (mut c, _, window) = painted(&mut server);
    assert_eq!(window_at(&server).loc.y, ORIGIN.y + 34);
    assert_eq!(pixel(&mut server, 10, 40), WHITE);
    point(&mut server, 14, 44);
    c.roundtrip(&mut server);
    let seen = Seen::Pointed {
        surface: window.surface,
        at: (10, 10),
    };
    assert!(c.seen.contains(&seen), "{:?}", c.seen);
}

#[test]
fn a_popup_at_the_monitors_edge_is_kept_on_it() {
    use wire::proto::{Iface, xdg_positioner, xdg_surface};
    let mut server = far();
    let (mut c, s, window) = painted(&mut server);
    let at = window_at(&server);
    // Anchored at the window's right edge, growing out of the monitor unless
    // slid back.
    let surface = c.surface(s.graphics);
    let xdg = c.xdg_surface(s, surface);
    let positioner = c.positioner(s, (60, 20), [at.size.w - 1, 5, 1, 1]);
    let slide = xdg_positioner::constraint_adjustment::SLIDE_X;
    c.send(|out| xdg_positioner::req::set_constraint_adjustment(out, positioner, slide));
    let popup = c.new_object(Iface::XdgPopup);
    c.send(|out| xdg_surface::req::get_popup(out, xdg, popup, Some(window.xdg), positioner));
    c.commit(surface);
    c.roundtrip(&mut server);
    let placed = c.seen.iter().find_map(|e| match e {
        Seen::Placed { at, .. } => Some(*at),
        _ => None,
    });
    let [x, _, w, _] = placed.expect("placed");
    // Window geometry starts 4 into the monitor.
    assert_eq!(4 + x + w, SCREEN.0, "{placed:?}");
}
