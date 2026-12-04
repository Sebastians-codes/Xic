//! Nested xic asks its host for what its clients hold.

mod client;
mod host;

use client::{Seen, TestClient, pool_file};
use host::Host;
use xic::desktop::Options;
use xic::event_loop::EventLoop;

struct Nested {
    host: Host,
    server: EventLoop,
    c: TestClient,
    surface: u32,
    shell: client::Shell,
    pointer: u32,
}

fn pump(n: &mut Nested) {
    for _ in 0..3 {
        n.c.pump(&mut n.server);
        n.host.pump(&mut n.server);
    }
}

/// A client with a window in nested xic, the host's pointer over it.
fn nested() -> Nested {
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((400, 300), options);
    host.pump(&mut server);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.keyboard(shell);
    let pointer = c.pointer(shell);
    let window = c.unmapped(shell);
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let pool = c.pool(shell.graphics, pool_file(40_000), 40_000);
    let buffer = c.buffer_in(pool, [0, 100, 100, 400], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    let mut n = Nested {
        host,
        server,
        c,
        surface: window.surface,
        shell,
        pointer,
    };
    pump(&mut n);
    n.host.enter_pointer();
    n.host.motion(14, 14);
    pump(&mut n);
    n
}

#[test]
fn a_clients_lock_locks_the_hosts_pointer_and_unlocking_leaves_it_at_the_hint() {
    let mut n = nested();
    assert_eq!(n.host.holds.pointer, None);
    let [_, lock] = n.c.constrain(true, n.surface, n.pointer, false);
    pump(&mut n);
    assert_eq!(n.host.holds.pointer.map(|p| p.1), Some(true));
    n.c.unlock_at(lock, n.surface, (50, 60));
    pump(&mut n);
    assert_eq!(n.host.holds.pointer, None);
    // The window starts at (4, 4).
    assert_eq!(n.host.holds.hint, Some((54, 64)));
}

#[test]
fn the_hosts_relative_motion_reaches_the_client() {
    let mut n = nested();
    n.c.relative(n.pointer);
    pump(&mut n);
    n.host.moved(3, -2);
    pump(&mut n);
    let heard = Seen::Relative([768, -512, 768]);
    assert!(n.c.seen.contains(&heard), "{:?}", n.c.seen);
}

#[test]
fn a_clients_inhibitor_inhibits_the_hosts_shortcuts_while_it_lives() {
    let mut n = nested();
    let [_, inhibitor] = n.c.inhibit(n.shell, n.surface);
    pump(&mut n);
    assert!(n.host.holds.keys.is_some());
    use wire::proto::zwp_keyboard_shortcuts_inhibitor_v1::req;
    n.c.send(|out| req::destroy(out, inhibitor));
    pump(&mut n);
    assert_eq!(n.host.holds.keys, None);
}
