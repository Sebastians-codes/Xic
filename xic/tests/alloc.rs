//! Steady-state dispatch in the server allocates nothing.

mod client;
#[path = "../wire/tests/counting/mod.rs"]
mod counting;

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
