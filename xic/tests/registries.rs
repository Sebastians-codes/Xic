//! A client that makes registry after registry and forgets them, as a game
//! under Wine's Wayland driver on NVIDIA does while it is not in front.

mod client;

use client::{Seen, TestClient, screen};
use layout::{MonitorId, Point, Size};
use xic::desktop::Plug;

const MANY: usize = 1000;

#[test]
fn a_client_with_very_many_registries_hears_of_a_monitor_and_lives() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    for _ in 0..MANY {
        c.get_registry();
    }
    c.roundtrip(&mut server);
    c.seen.clear();
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new("A", "B", "C"),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 800, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    c.roundtrip(&mut server);
    let told = c.seen.iter();
    let told =
        told.filter(|s| matches!(s, Seen::Global { interface, .. } if interface == "wl_output"));
    assert_eq!(told.count(), 128);
    assert_eq!(server.server().clients().count(), 1);
}

#[test]
fn only_what_stands_for_something_is_gone_over_for_a_motion() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.open_window(&mut server, shell);
    c.roundtrip(&mut server);
    let gone_over = |server: &xic::event_loop::EventLoop| {
        let (_, client) = server.server().clients().next().unwrap();
        client.resources.iter().count()
    };
    let before = gone_over(&server);
    for _ in 0..MANY {
        c.get_registry();
    }
    c.roundtrip(&mut server);
    assert_eq!(gone_over(&server), before);
}
