//! A monitor that goes before a client has read of it: the client binds what
//! it was told of, gets an object that does nothing, and is not ended for it.

mod client;

use client::{Capture, Heard, Seen, Shell, TestClient};
use layout::{MonitorId, Point, Size};
use wire::proto::{
    Iface, xdg_toplevel, zwlr_layer_shell_v1 as layers, zxdg_output_manager_v1 as xdg_outputs,
};
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const LEFT: Size = Size { w: 1000, h: 600 };

fn beside() -> Plug {
    let (make, model, serial) = config::ASUS;
    Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: LEFT.w, y: 0 },
        scale: 120,
        refresh: 60_000,
    }
}

/// The names of the monitors the client has been told of.
fn outputs(c: &TestClient) -> Vec<u32> {
    let name = |s: &Seen| match s {
        Seen::Global {
            name, interface, ..
        } if interface == "wl_output" => Some(*name),
        _ => None,
    };
    c.seen.iter().filter_map(name).collect()
}

/// A trusted client on two monitors, and the second one's name, which goes
/// before the client hears of that.
fn gone() -> (EventLoop, TestClient, Shell, u32) {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(LEFT)));
    server.plug_monitor(beside());
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    let name = outputs(&c)[1];
    server.input(Input::Unplug(1));
    (server, c, shell, name)
}

/// The same, and the monitor bound after it has gone.
fn bound_gone() -> (EventLoop, TestClient, Shell, u32) {
    let (mut server, mut c, shell, name) = gone();
    let output = c.bind(name, "wl_output", 4);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    (server, c, shell, output)
}

#[test]
fn binding_a_monitor_already_gone_gives_an_object_that_says_nothing() {
    let (mut server, mut c, _, name) = gone();
    c.seen.clear();
    let output = c.bind(name, "wl_output", 4);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None, "{:?}", c.seen);
    assert!(c.seen.contains(&Seen::GlobalRemoved(name)), "{:?}", c.seen);
    let told = format!("{:?}", c.seen);
    assert!(!told.contains("Output"), "{told}");
    // It can be given back like any.
    c.send(|out| wire::proto::wl_output::req::release(out, output));
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
}

#[test]
fn a_name_never_announced_is_still_refused() {
    let (mut server, mut c, _, name) = gone();
    c.bind(name + 1, "wl_output", 4);
    c.pump(&mut server);
    assert!(c.error().is_some(), "{:?}", c.seen);
}

#[test]
fn another_interface_or_version_for_a_gone_monitor_is_still_refused() {
    for (interface, version) in [("wl_seat", 4), ("wl_output", 0), ("wl_output", 5)] {
        let (mut server, mut c, _, name) = gone();
        c.bind(name, interface, version);
        c.pump(&mut server);
        assert!(c.error().is_some(), "{interface} {version}: {:?}", c.seen);
    }
}

#[test]
fn a_lock_surface_on_a_gone_monitor_ends_nothing_and_uncovers_nothing() {
    let (mut server, mut c, shell, output) = bound_gone();
    let manager = c.bound("ext_session_lock_manager_v1");
    let lock = c.lock(manager);
    c.roundtrip(&mut server);
    let surface = c.surface(shell.graphics);
    let cover = c.lock_surface(lock, surface, output);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    assert!(server.server().locked());
    let configured = |s: &Seen| matches!(s, Seen::Cover { object, .. } if *object == cover);
    assert!(!c.seen.iter().any(configured), "{:?}", c.seen);
    c.destroy_cover(cover);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    assert!(server.server().locked());
}

#[test]
fn a_layer_surface_on_a_gone_monitor_is_closed() {
    let (mut server, mut c, shell, output) = bound_gone();
    let layer_shell = c.bound("zwlr_layer_shell_v1");
    let surface = c.surface(shell.graphics);
    let id = c.new_object(Iface::ZwlrLayerSurfaceV1);
    c.send(|out| {
        layers::req::get_layer_surface(out, layer_shell, id, surface, Some(output), 3, "test")
    });
    c.anchor(id, 15, (0, 0));
    c.commit(surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    assert!(c.seen.contains(&Seen::NotLocked(id)), "{:?}", c.seen);
}

#[test]
fn fullscreen_on_a_gone_monitor_uses_one_that_is_there() {
    let (mut server, mut c, shell, output) = bound_gone();
    let window = c.open_window(&mut server, shell);
    c.send(|out| xdg_toplevel::req::set_fullscreen(out, window.toplevel, Some(output)));
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    assert!(c.has_state(window, xdg_toplevel::state::FULLSCREEN));
}

#[test]
fn what_else_is_asked_of_a_gone_monitor_says_it_is_over() {
    let (mut server, mut c, _, output) = bound_gone();
    let control = c.output_power(output);
    let manager = c.bound("zxdg_output_manager_v1");
    let xdg = c.new_object(Iface::ZxdgOutputV1);
    c.send(|out| xdg_outputs::req::get_xdg_output(out, manager, xdg, output));
    let capture = Capture {
        sources: c.bound("ext_output_image_capture_source_manager_v1"),
        manager: c.bound("ext_image_copy_capture_manager_v1"),
        output,
    };
    let session = c.capture_session(capture, 0);
    assert_eq!(c.heard(&mut server, session), [Heard::Stopped]);
    assert_eq!(c.error(), None);
    assert!(c.seen.contains(&Seen::HeadGone(control)), "{:?}", c.seen);
}
