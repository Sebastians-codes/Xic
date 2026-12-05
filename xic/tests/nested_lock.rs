//! Locking xic nested in a host: its window's content is covered, and the
//! locker is told only once the host has shown that.

mod client;
mod host;

use client::{Seen, Shell, TestClient};
use host::Host;
use xic::desktop::Options;
use xic::event_loop::EventLoop;

const REFRESH: u32 = 16_000_000;
const SIZE: (i32, i32) = (200, 120);

fn nested(refresh: Option<u32>) -> (Host, EventLoop) {
    let options = Options {
        demo: 1,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start(SIZE, options);
    host.display.refresh = refresh;
    host.display.callbacks_first = true;
    host.pump(&mut server);
    (host, server)
}

/// A locker that has asked for the lock.
fn asking(server: &mut EventLoop) -> (TestClient, u32) {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.pump(server);
    let _: Shell = c.shell();
    let manager = c.bound("ext_session_lock_manager_v1");
    let lock = c.lock(manager);
    c.pump(server);
    (c, lock)
}

fn last(host: &Host) -> u32 {
    host.pixel(SIZE.0 / 2, SIZE.1 / 2) & 0x00ff_ffff
}

#[test]
fn a_host_that_tells_when_it_showed_a_picture_is_waited_for() {
    let (mut host, mut server) = nested(Some(REFRESH));
    host.exchange(&mut server);
    assert_ne!(last(&host), 0, "the demo window");
    let (mut c, lock) = asking(&mut server);
    host.exchange(&mut server);
    c.pump(&mut server);
    // A callback or two may be due before the cover can be committed.
    let mut refreshes = 0;
    while !c.seen.contains(&Seen::Locked(lock)) {
        assert!(refreshes < 4, "never told: {:?}", c.seen);
        host.refresh(&mut server);
        host.exchange(&mut server);
        c.pump(&mut server);
        refreshes += 1;
    }
    assert!(refreshes >= 1, "told before anything was shown");
    assert_eq!(last(&host), 0, "covered");
}

#[test]
fn a_host_that_does_not_is_asked_for_its_next_frame() {
    let (mut host, mut server) = nested(None);
    let (mut c, lock) = asking(&mut server);
    assert!(!c.seen.contains(&Seen::Locked(lock)));
    host.pump(&mut server);
    c.pump(&mut server);
    assert!(c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
    assert_eq!(last(&host), 0, "covered");
    assert_eq!(server.sleep_limit(), None);
}
