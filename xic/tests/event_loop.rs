//! The loop itself: it sleeps when idle, drops clients that leave or stop
//! reading, and stays usable.

mod client;

use std::time::{Duration, Instant};

use client::{LIMIT, Scenario, TestClient, settle};
use wire::proto::wl_display;
use xic::event_loop::EventLoop;
use xic::server::Settings;

#[test]
fn an_idle_loop_does_not_wake() {
    let mut scenario = Scenario::new().client("a").client("b").bind("wl_fixes");
    let mark = scenario.server.wakeups().total();
    assert!(mark > 0);
    for _ in 0..3 {
        assert_eq!(scenario.server.turn(Some(Duration::ZERO)).unwrap(), 0);
    }
    assert_eq!(scenario.server.wakeups().since(mark), 0);
    scenario.expect_alive();
}

#[test]
fn a_client_that_leaves_is_removed_and_the_loop_sleeps_again() {
    let mut server = EventLoop::headless(Settings::default());
    drop(TestClient::connect(&mut server));
    settle(&mut server);
    assert_eq!(server.server().clients().count(), 0);
    assert_eq!(server.turn(Some(Duration::ZERO)).unwrap(), 0);
}

#[test]
fn a_client_that_stops_reading_is_disconnected_at_the_cap() {
    let mut server = EventLoop::headless(Settings {
        outgoing_cap: 4096,
        ..Settings::default()
    });
    let mut reader = TestClient::connect(&mut server);
    let mut deaf = TestClient::connect(&mut server);
    let start = Instant::now();
    let mut asked = 0;
    while server.server().clients().count() == 2 {
        // The server frees the callback at once, so its id can be used again
        // without reading the answer.
        for _ in 0..100 {
            deaf.send(|out| wl_display::req::sync(out, 1, 2));
        }
        // Fails once the server has hung up.
        let _ = deaf.conn.flush();
        settle(&mut server);
        asked += 100;
        let pending = server.server().clients().map(|(_, c)| c.conn.pending());
        assert!(pending.max().unwrap_or(0) <= 4096 + 4096);
        assert!(start.elapsed() < LIMIT, "still connected after {asked}");
    }
    assert!(asked > 100);
    reader.roundtrip(&mut server);
}

#[test]
fn the_clock_reaches_the_server_only_as_input() {
    let mut server = EventLoop::headless(Settings::default());
    assert_eq!(server.server().shared.now, Duration::ZERO);
    server.advance(Duration::from_millis(16));
    assert_eq!(server.server().shared.now, Duration::from_millis(16));
}
