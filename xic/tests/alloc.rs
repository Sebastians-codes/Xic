//! Steady-state dispatch in the server allocates nothing.

mod client;
#[path = "../wire/tests/counting/mod.rs"]
mod counting;
mod host;

use std::time::Duration;

use client::{Seen, TestClient};
use counting::allocations;
use wire::proto::wl_fixes;
use xic::event_loop::EventLoop;
use xic::server::Settings;

/// Asks for a sync and makes and destroys a registry, then lets only the
/// server's work be counted.
fn round(server: &mut EventLoop, client: &mut TestClient, fixes: u32) -> usize {
    client.seen.clear();
    client.sync();
    let registry = client.get_registry();
    client.send(|out| wl_fixes::req::destroy_registry(out, fixes, registry));
    client.conn.flush().unwrap();
    let counted = allocations(|| while server.turn(Some(Duration::ZERO)).unwrap() > 0 {});
    client.pump(server);
    assert!(
        client.seen.contains(&Seen::Deleted(registry)),
        "{:?}",
        client.seen
    );
    counted
}

#[test]
fn dispatching_requests_allocates_nothing() {
    let mut server = EventLoop::headless(Settings::default());
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let (name, _) = client.global("wl_fixes").unwrap();
    let fixes = client.bind(name, "wl_fixes", 1);
    client.pump(&mut server);
    for _ in 0..3 {
        round(&mut server, &mut client, fixes);
    }
    let counted: usize = (0..200)
        .map(|_| round(&mut server, &mut client, fixes))
        .sum();
    assert_eq!(counted, 0);
}

/// Moving focus across the strip redraws, and scrolls it frame by frame.
#[test]
fn building_and_showing_a_frame_allocates_nothing() {
    use xic::desktop::Options;
    use xic::input::bindings::key;

    let options = Options {
        demo: 3,
        alt_is_mod: false,
    };
    let (mut host, mut server) = host::Host::start((320, 200), options);
    host.pump(&mut server);
    host.counter = |run| allocations(run);
    let mut round = |code| {
        host.modifiers(0x40);
        host.key(code);
        host.pump_counted(&mut server)
    };
    for _ in 0..4 {
        round(key::H);
        round(key::L);
    }
    let counted: usize = (0..50).map(|_| round(key::H) + round(key::L)).sum();
    assert_eq!(counted, 0);
}
