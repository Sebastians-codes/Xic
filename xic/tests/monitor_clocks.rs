//! Commit timing with two monitors: a commit waiting for its time is let go
//! by the refreshes of the monitor its surface is on.

mod client;

use std::time::Duration;

use client::{TestClient, Window};
use layout::{MonitorId, Point, Size};
use wire::proto::wp_presentation_feedback::kind;
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

fn two() -> EventLoop {
    let (make, model, serial) = config::ASUS;
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(Size { w: 1000, h: 600 })));
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 1000, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    server
}

fn micros(value: u64) -> Duration {
    Duration::from_micros(value)
}

/// A window on monitor `number`, and a commit timer for it.
fn on(server: &mut EventLoop, number: u32) -> (TestClient, Window, u32) {
    server.input(Input::Monitor(number, Event::Pointer { x: 5, y: 5 }));
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let timing = c.bound("wp_commit_timing_manager_v1");
    c.pointer(s);
    c.roundtrip(server);
    let window = c.open_window(server, s);
    c.roundtrip(server);
    c.acknowledge(window.xdg);
    let (size, _) = c.told(window);
    let buffer = c.painted(s.graphics, size, 0xffff_ffff);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    let timer = c.timer(timing, window.surface);
    (c, window, timer)
}

/// Monitor `number` showed a picture at `at`, refreshing every `refresh` µs.
fn shown(server: &mut EventLoop, number: u32, at: Duration, refresh: u32) {
    server.input(Input::Monitor(
        number,
        Event::Presented {
            picture: 1,
            at,
            refresh: refresh * 1000,
            sequence: 1,
            flags: kind::VSYNC,
        },
    ));
}

#[test]
fn a_timed_commit_goes_by_the_refreshes_of_its_own_monitor() {
    let mut server = two();
    let mut left = on(&mut server, 0);
    let mut right = on(&mut server, 1);
    server.advance(micros(128_000));
    shown(&mut server, 0, micros(120_000), 6_000);
    // The latest heard of, which the left one's commit must not go by.
    shown(&mut server, 1, micros(128_000), 16_000);
    let due = |server: &mut EventLoop, (c, window, timer): &mut (TestClient, Window, u32)| {
        c.timestamp(*timer, micros(140_000));
        c.commit(window.surface);
        c.pump(server);
        server.server().commit_deadline()
    };
    assert_eq!(due(&mut server, &mut left), Some(micros(138_750)));
    // An eighth into the slower one's refresh before the time.
    assert_eq!(due(&mut server, &mut right), Some(micros(130_000)));
    server.advance(micros(2_000));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.server().commit_deadline(), Some(micros(138_750)));
}
