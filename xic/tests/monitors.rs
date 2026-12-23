//! Two headless monitors: outputs for clients, windows, layer surfaces and
//! the lock on each, and monitors coming and going while xic runs.

mod client;
mod panel;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, scratch};
use layout::{MonitorId, Point, Size};
use wire::proto::{
    Iface, wl_output, wl_subsurface, wp_fractional_scale_manager_v1, zwlr_layer_shell_v1 as shell,
    zxdg_output_manager_v1,
};
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

use panel::{BAR, GREEN, WHITE, YELLOW, keys};

const LEFT: Size = Size { w: 1000, h: 600 };
const RIGHT: Size = Size { w: 600, h: 300 };
const LOGO: u32 = 0x40;

/// The monitor beside the panel, to its right.
fn beside() -> Plug {
    let (make, model, serial) = config::ASUS;
    Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: RIGHT,
        origin: Point { x: LEFT.w, y: 0 },
        scale: 120,
        refresh: 144_000,
    }
}

fn two() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(LEFT)));
    server.plug_monitor(beside());
    server
}

/// The pointer on monitor `number`, at its own `(x, y)`.
fn point_on(server: &mut EventLoop, number: u32, x: i32, y: i32) {
    server.input(Input::Monitor(number, Event::Pointer { x, y }));
}

fn pixel_on(server: &mut EventLoop, number: u32, (x, y): (i32, i32)) -> u32 {
    let (size, pixels) = server.picture_of(number);
    pixels[(y * size.w + x) as usize] & 0x00ff_ffff
}

/// The registry names of the outputs a client has been told of, oldest
/// first.
fn outputs(c: &TestClient) -> Vec<u32> {
    let mut found = Vec::new();
    for seen in &c.seen {
        match seen {
            Seen::Global {
                name, interface, ..
            } if interface == "wl_output" => found.push(*name),
            Seen::GlobalRemoved(gone) => found.retain(|n| n != gone),
            _ => {}
        }
    }
    found
}

fn joined(server: &mut EventLoop, mut c: TestClient) -> (TestClient, Shell) {
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.pointer(s);
    c.roundtrip(server);
    (c, s)
}

fn app(server: &mut EventLoop) -> (TestClient, Shell) {
    let c = TestClient::connect(server);
    joined(server, c)
}

/// A window painted white all over its place.
fn painted(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> Window {
    let window = c.open_window(server, s);
    c.roundtrip(server);
    c.acknowledge(window.xdg);
    let (size, _) = c.told(window);
    let buffer = c.painted(s.graphics, size, WHITE);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

/// The monitor the focused window is on.
fn host(server: &EventLoop) -> String {
    let layout = server.desktop().layout();
    let placed = layout.focus().and_then(|w| layout.placement(w));
    let info = placed.and_then(|p| layout.monitor_info(p.monitor));
    info.expect("a window").connector.clone()
}

#[test]
fn each_monitor_is_an_output_that_comes_and_goes() {
    let mut server = two();
    let (mut c, _) = app(&mut server);
    let names = outputs(&c);
    assert_eq!(names.len(), 2);
    let second = c.bind(names[1], "wl_output", wl_output::VERSION);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Geometry(LEFT.w, 0)), "{second}");
    server.input(Input::Unplug(1));
    c.roundtrip(&mut server);
    assert_eq!(outputs(&c), names[..1]);
    server.plug_monitor(beside());
    c.roundtrip(&mut server);
    let again = outputs(&c);
    assert_eq!(again.len(), 2);
    assert_ne!(again[1], names[1], "names are never reused");
}

#[test]
fn a_window_opens_where_the_focus_is_and_is_drawn_and_pointed_at_there() {
    let mut server = two();
    point_on(&mut server, 1, 5, 5);
    let (mut c, s) = app(&mut server);
    let window = painted(&mut server, &mut c, s);
    assert_eq!(host(&server), "HDMI-A-1");
    // As large as that monitor allows.
    assert_eq!(c.told(window).0, (RIGHT.w - 8, RIGHT.h - 8));
    assert_eq!(pixel_on(&mut server, 1, (10, 10)), WHITE);
    assert_ne!(pixel_on(&mut server, 0, (10, 10)), WHITE);
    point_on(&mut server, 0, 500, 500);
    c.roundtrip(&mut server);
    c.seen.clear();
    point_on(&mut server, 1, 14, 24);
    c.roundtrip(&mut server);
    let pointed = Seen::Pointed {
        surface: window.surface,
        at: (10, 20),
    };
    assert!(c.seen.contains(&pointed), "{:?}", c.seen);
}

#[test]
fn focus_goes_with_the_keys_to_the_next_monitor_and_back() {
    let mut server = two();
    let (mut c, s) = app(&mut server);
    painted(&mut server, &mut c, s);
    assert_eq!(host(&server), "nested");
    point_on(&mut server, 1, 5, 5);
    painted(&mut server, &mut c, s);
    assert_eq!(host(&server), "HDMI-A-1");
    keys(&mut server, LOGO, xic::input::bindings::key::H);
    assert_eq!(host(&server), "nested");
}

#[test]
fn an_unplugged_monitors_window_moves_over_and_goes_home_again() {
    let mut server = two();
    point_on(&mut server, 1, 5, 5);
    let (mut c, s) = app(&mut server);
    let window = painted(&mut server, &mut c, s);
    server.input(Input::Unplug(1));
    c.roundtrip(&mut server);
    // On the panel now, behind what the panel shows until asked for.
    keys(&mut server, LOGO, xic::input::bindings::key::DIGIT_1 + 5);
    c.roundtrip(&mut server);
    assert_eq!(host(&server), "nested");
    assert_eq!(c.told(window).0, (LEFT.w - 8, LEFT.h - 8));
    server.plug_monitor(beside());
    c.roundtrip(&mut server);
    assert_eq!(host(&server), "HDMI-A-1");
    assert_eq!(c.told(window).0, (RIGHT.w - 8, RIGHT.h - 8));
}

#[test]
fn a_popup_is_kept_on_its_windows_monitor() {
    use wire::proto::{xdg_positioner, xdg_surface};
    let mut server = two();
    point_on(&mut server, 1, 5, 5);
    let (mut c, s) = app(&mut server);
    let window = painted(&mut server, &mut c, s);
    let surface = c.surface(s.graphics);
    let xdg = c.xdg_surface(s, surface);
    let positioner = c.positioner(s, (60, 20), [c.told(window).0.0 - 1, 5, 1, 1]);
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
    assert_eq!(4 + x + w, RIGHT.w, "{placed:?}");
}

/// A bar of height 20 on `output`, or where the focus is.
fn bar(server: &mut EventLoop, c: &mut TestClient, s: Shell, output: Option<u32>) -> (u32, u32) {
    let shell_id = c.bound("zwlr_layer_shell_v1");
    let surface = c.surface(s.graphics);
    let layered = c.new_object(Iface::ZwlrLayerSurfaceV1);
    let top = shell::layer::TOP;
    c.send(|out| {
        shell::req::get_layer_surface(out, shell_id, layered, surface, output, top, "bar")
    });
    c.anchor(layered, BAR, (0, 20));
    c.zone(layered, 20);
    c.commit(surface);
    c.roundtrip(server);
    (surface, layered)
}

fn show(server: &mut EventLoop, c: &mut TestClient, s: Shell, (surface, layered): (u32, u32)) {
    let (serial, size) = c.cover(layered);
    c.ack_layer(layered, serial);
    let buffer = c.painted(s.graphics, size, GREEN);
    c.attach(surface, Some(buffer));
    c.commit(surface);
    c.roundtrip(server);
}

#[test]
fn a_bar_goes_on_the_output_it_asks_for_and_keeps_room_there_only() {
    let mut server = two();
    let c = TestClient::connect_trusted(&mut server);
    let (mut c, s) = joined(&mut server, c);
    let second = c.bind(outputs(&c)[1], "wl_output", wl_output::VERSION);
    let up = bar(&mut server, &mut c, s, Some(second));
    assert_eq!(c.cover(up.1).1, (RIGHT.w, 20));
    show(&mut server, &mut c, s, up);
    assert_eq!(pixel_on(&mut server, 1, (300, 10)), GREEN);
    assert_ne!(pixel_on(&mut server, 0, (300, 10)), GREEN);
    let dump = server.dump();
    assert!(dump.contains("work 600x280+1000+20"), "{dump}");
    assert!(dump.contains("work 1000x600+0+0"), "{dump}");
    // Its monitor goes: it is closed, not moved.
    c.seen.clear();
    server.input(Input::Unplug(1));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::NotLocked(up.1)), "{:?}", c.seen);
    assert_ne!(pixel_on(&mut server, 0, (300, 10)), GREEN);
}

#[test]
fn a_bar_that_asks_for_no_output_gets_the_focused_one_and_stays() {
    let mut server = two();
    point_on(&mut server, 1, 5, 5);
    let c = TestClient::connect_trusted(&mut server);
    let (mut c, s) = joined(&mut server, c);
    let up = bar(&mut server, &mut c, s, None);
    assert_eq!(c.cover(up.1).1, (RIGHT.w, 20));
    show(&mut server, &mut c, s, up);
    point_on(&mut server, 0, 500, 500);
    c.roundtrip(&mut server);
    assert_eq!(pixel_on(&mut server, 1, (300, 10)), GREEN);
}

#[test]
fn the_lock_covers_every_monitor_with_its_own_surface_or_the_blank() {
    let mut server = two();
    let (mut other, s) = app(&mut server);
    painted(&mut server, &mut other, s);
    let c = TestClient::connect_trusted(&mut server);
    let (mut c, s) = joined(&mut server, c);
    let manager = c.bound("ext_session_lock_manager_v1");
    let names = outputs(&c);
    let [first, second] = [names[0], names[1]];
    let second = c.bind(second, "wl_output", wl_output::VERSION);
    let first = c.bind(first, "wl_output", wl_output::VERSION);
    let lock = c.lock(manager);
    let surface = c.surface(s.graphics);
    let cover = c.lock_surface(lock, surface, second);
    c.roundtrip(&mut server);
    let (serial, size) = c.cover(cover);
    assert_eq!(size, (RIGHT.w, RIGHT.h));
    c.ack_cover(cover, serial);
    let buffer = c.painted(s.graphics, size, YELLOW);
    c.attach(surface, Some(buffer));
    c.commit(surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel_on(&mut server, 1, (10, 10)), YELLOW);
    assert_eq!(pixel_on(&mut server, 0, (10, 10)), config::LOCK_BLANK);
    // The other monitor gets its own, and one plugged in now only the blank.
    let surface = c.surface(s.graphics);
    let cover = c.lock_surface(lock, surface, first);
    c.roundtrip(&mut server);
    assert_eq!(c.cover(cover).1, (LEFT.w, LEFT.h));
    let mut third = beside();
    (third.number, third.connector) = (2, "DP-2".to_owned());
    third.origin = Point {
        x: LEFT.w + RIGHT.w,
        y: 0,
    };
    server.plug_monitor(third);
    assert_eq!(pixel_on(&mut server, 2, (10, 10)), config::LOCK_BLANK);
}

#[test]
fn a_session_with_monitors_coming_and_going_replays_to_the_same_state() {
    let dir = scratch("monitors");
    let path = dir.join("two.xicrec");
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(&path).unwrap();
    server.input(Input::Backend(Event::Resized(LEFT)));
    server.plug_monitor(beside());
    point_on(&mut server, 1, 5, 5);
    let (mut c, s) = app(&mut server);
    painted(&mut server, &mut c, s);
    server.input(Input::Unplug(1));
    server.input(Input::Monitor(0, Event::Frame));
    c.roundtrip(&mut server);
    let dump = server.dump();
    drop(server);
    let file = std::fs::read(&path).unwrap();
    let replayed = xic::record::replay(&file, Settings::default(), None).unwrap();
    let again = replayed.server.dump();
    assert_eq!(again, dump);
}

/// Both outputs bound: the objects, the panel's first.
fn bound(server: &mut EventLoop, c: &mut TestClient) -> [u32; 2] {
    let names = outputs(c);
    let found = [0, 1].map(|at| c.bind(names[at], "wl_output", wl_output::VERSION));
    c.roundtrip(server);
    found
}

fn onto(c: &TestClient, surface: u32) -> Vec<(u32, bool)> {
    let of = c.seen.iter().filter_map(|s| match *s {
        Seen::Onto {
            surface: s,
            output,
            entered,
        } if s == surface => Some((output, entered)),
        _ => None,
    });
    of.collect()
}

#[test]
fn a_surface_is_told_which_monitor_it_is_on_also_when_it_moves() {
    let mut server = two();
    let (mut c, s) = app(&mut server);
    let [panel, other] = bound(&mut server, &mut c);
    point_on(&mut server, 1, 5, 5);
    let window = painted(&mut server, &mut c, s);
    assert_eq!(onto(&c, window.surface), [(other, true)]);
    c.seen.clear();
    server.input(Input::Unplug(1));
    keys(&mut server, LOGO, xic::input::bindings::key::DIGIT_1 + 5);
    c.roundtrip(&mut server);
    let moved = onto(&c, window.surface);
    assert_eq!(moved, [(other, false), (panel, true)]);
}

#[test]
fn an_output_bound_late_hears_of_the_surfaces_already_on_it() {
    let mut server = two();
    let (mut c, s) = app(&mut server);
    let window = painted(&mut server, &mut c, s);
    let [panel, _] = bound(&mut server, &mut c);
    assert_eq!(onto(&c, window.surface), [(panel, true)]);
}

/// Nothing moves when the held commit takes effect and no request follows
/// it, and the client is told all the same.
#[test]
fn a_surface_mapped_by_a_held_commit_is_told_its_monitor() {
    let mut server = two();
    let (mut c, s) = app(&mut server);
    let [panel, _] = bound(&mut server, &mut c);
    let window = painted(&mut server, &mut c, s);
    let child = c.surface(s.graphics);
    let link = c.subsurface(s.graphics, child, window.surface);
    c.send(|out| wl_subsurface::req::set_desync(out, link));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    let manager = c.bound("wp_commit_timing_manager_v1");
    let timer = c.timer(manager, child);
    let buffer = c.buffer(s.graphics);
    c.timestamp(timer, Duration::from_secs(5));
    c.attach(child, Some(buffer));
    c.commit(child);
    c.pump(&mut server);
    assert_eq!(onto(&c, child), []);
    server.advance(Duration::from_secs(6));
    server.turn(Some(Duration::ZERO)).unwrap();
    c.roundtrip(&mut server);
    assert_eq!(onto(&c, child), [(panel, true)]);
}

#[test]
fn a_surface_draws_at_the_scale_of_its_own_monitor() {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(LEFT)));
    let mut plug = beside();
    plug.scale = 180;
    server.plug_monitor(plug);
    point_on(&mut server, 1, 5, 5);
    let (mut c, s) = app(&mut server);
    let window = painted(&mut server, &mut c, s);
    let manager = c.bound("wp_fractional_scale_manager_v1");
    let fraction = c.new_object(Iface::WpFractionalScaleV1);
    c.send(|out| {
        wp_fractional_scale_manager_v1::req::get_fractional_scale(
            out,
            manager,
            fraction,
            window.surface,
        )
    });
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Scale(180)), "{:?}", c.seen);
    // Moved to the panel, it hears the panel's.
    server.input(Input::Unplug(1));
    keys(&mut server, LOGO, xic::input::bindings::key::DIGIT_1 + 5);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Scale(120)), "{:?}", c.seen);
}

#[test]
fn a_monitors_refresh_calls_only_the_surfaces_on_it() {
    let mut server = two();
    let (mut c, s) = app(&mut server);
    let left = painted(&mut server, &mut c, s);
    point_on(&mut server, 1, 5, 5);
    let right = painted(&mut server, &mut c, s);
    // Whatever waited from opening them is over.
    server.input(Input::Frame);
    c.roundtrip(&mut server);
    let waits = [left, right].map(|w| {
        let callback = c.frame(w.surface);
        c.commit(w.surface);
        callback
    });
    c.roundtrip(&mut server);
    c.seen.clear();
    server.input(Input::Monitor(1, Event::Frame));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Done(waits[1])), "{:?}", c.seen);
    assert!(!c.seen.contains(&Seen::Done(waits[0])), "{:?}", c.seen);
    server.input(Input::Backend(Event::Frame));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Done(waits[0])), "{:?}", c.seen);
}

#[test]
fn xdg_output_says_where_each_monitor_lies_and_how_large_it_is() {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(LEFT)));
    let mut plug = beside();
    plug.scale = 150;
    server.plug_monitor(plug.clone());
    let (mut c, _) = app(&mut server);
    let [_, other] = bound(&mut server, &mut c);
    let manager = c.bound("zxdg_output_manager_v1");
    let made = c.new_object(Iface::ZxdgOutputV1);
    c.send(|out| zxdg_output_manager_v1::req::get_xdg_output(out, manager, made, other));
    c.roundtrip(&mut server);
    assert!(
        c.seen.contains(&Seen::LogicalPosition(1000, 0)),
        "{:?}",
        c.seen
    );
    assert!(
        c.seen.contains(&Seen::LogicalSize(480, 240)),
        "{:?}",
        c.seen
    );
    c.seen.clear();
    plug.origin = Point { x: -480, y: 0 };
    server.plug_monitor(plug);
    c.roundtrip(&mut server);
    assert!(
        c.seen.contains(&Seen::LogicalPosition(-480, 0)),
        "{:?}",
        c.seen
    );
}
