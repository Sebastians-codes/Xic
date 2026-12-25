//! A monitor is shown again with nothing new only for clients that wait for
//! its own refresh and are in sight: each such picture takes a refresh a
//! fullscreen game's next frame then misses.

mod client;
mod panel;

use std::time::Duration;

use client::Seen;
use layout::{MonitorId, Point, Size};
use wire::proto::zwlr_layer_shell_v1::layer;
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::render::scene::Plane;

use panel::*;

/// [`server`] with a second monitor to the right.
fn two() -> EventLoop {
    let (make, model, serial) = config::ASUS;
    let mut server = server();
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: SCREEN.0, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    server
}

/// A widget on the bottom layer of the monitor that has the focus.
fn widget(server: &mut EventLoop) -> (Panel, Up) {
    let mut p = panel(server);
    let up = p.map(server, ask(layer::BOTTOM, CORNER, (50, 50), GREEN));
    (p, up)
}

/// The widget asks to be told of the next frame; the callback.
fn waits(server: &mut EventLoop, p: &mut Panel, up: Up) -> u32 {
    // Ids are given out again: nothing heard of an earlier one counts.
    p.c.seen.clear();
    let callback = p.c.frame(up.surface);
    p.c.commit(up.surface);
    p.c.roundtrip(server);
    callback
}

fn told(server: &mut EventLoop, p: &mut Panel, callback: u32) -> bool {
    p.c.roundtrip(server);
    p.c.seen.contains(&Seen::Done(callback))
}

#[test]
fn accepts_a_widget_s_wait_for_its_own_monitor_s_refresh() {
    let mut server = two();
    server.input(Input::Monitor(1, Event::Pointer { x: 5, y: 5 }));
    let (mut p, up) = widget(&mut server);
    let callback = waits(&mut server, &mut p, up);
    assert!(server.wants_frames(1));
    server.input(Input::Monitor(1, Event::Frame));
    assert!(told(&mut server, &mut p, callback));
    assert!(!server.wants_frames(1));
}

#[test]
fn rejects_a_widget_on_another_monitor_as_a_wait_for_this_one_s_refresh() {
    let mut server = two();
    server.input(Input::Monitor(1, Event::Pointer { x: 5, y: 5 }));
    let (mut p, up) = widget(&mut server);
    // It draws at half the refresh of its monitor while the other's go by:
    // none of those is a reason to show that one again.
    for _ in 0..3 {
        let callback = waits(&mut server, &mut p, up);
        for _ in 0..4 {
            assert!(!server.wants_frames(0));
            server.input(Input::Backend(Event::Frame));
        }
        assert!(!told(&mut server, &mut p, callback));
        server.input(Input::Monitor(1, Event::Frame));
        assert!(told(&mut server, &mut p, callback));
    }
}

fn settle(server: &mut EventLoop) {
    while server.desktop().animating() {
        server.advance(Duration::from_millis(16));
        server.frame();
    }
    server.frame();
}

/// How much of the layers beneath the windows is drawn.
fn beneath(server: &EventLoop) -> usize {
    let server = server.server();
    let output = server.output_global("nested").expect("told of it");
    let mut out = Vec::new();
    for plane in [Plane::Wallpaper, Plane::Beneath] {
        server.compose_layers(plane, output, &mut out);
    }
    out.len()
}

/// A window and a widget under it, all grown in.
fn under() -> (EventLoop, App, Panel, Up) {
    let mut server = server();
    let a = app(&mut server);
    let (p, up) = widget(&mut server);
    settle(&mut server);
    (server, a, p, up)
}

#[test]
fn rejects_a_frame_for_a_widget_under_a_fullscreen_window() {
    for layer in [layer::BOTTOM, layer::BACKGROUND] {
        let mut server = server();
        let _a = app(&mut server);
        let mut p = panel(&mut server);
        let up = p.map(&mut server, ask(layer, CORNER, (50, 50), GREEN));
        settle(&mut server);
        assert_eq!(beneath(&server), 1);
        keys(&mut server, LOGO_SHIFT, key::F);
        settle(&mut server);
        let callback = waits(&mut server, &mut p, up);
        assert!(
            !server.wants_frames(0),
            "it would have the game shown again"
        );
        server.frame();
        assert!(!told(&mut server, &mut p, callback));
        assert_eq!(beneath(&server), 0, "nor is it drawn");
        // Back in sight, it is told.
        keys(&mut server, LOGO_SHIFT, key::F);
        settle(&mut server);
        assert!(told(&mut server, &mut p, callback));
        assert_eq!(beneath(&server), 1);
    }
}

#[test]
fn accepts_a_frame_for_a_widget_beside_a_fullscreen_window_still_growing() {
    let (mut server, _a, mut p, up) = under();
    keys(&mut server, LOGO_SHIFT, key::F);
    assert!(server.desktop().animating());
    let callback = waits(&mut server, &mut p, up);
    assert!(server.wants_frames(0));
    assert_eq!(beneath(&server), 1, "it shows around the window");
    server.frame();
    assert!(told(&mut server, &mut p, callback));
}
