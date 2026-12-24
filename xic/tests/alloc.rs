//! Steady-state dispatch in the server allocates nothing.

mod client;
#[path = "../wire/tests/counting/mod.rs"]
mod counting;
mod host;

use std::time::Duration;

use client::{Graphics, Seen, TestClient};
use counting::allocations;
use wire::proto::{wl_fixes, wl_surface};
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

/// Alt+Tab's cards, twenty windows of them: a step along the row, its picture
/// and one more of the cards as they are.
#[test]
fn stepping_through_and_drawing_the_cards_allocates_nothing() {
    use layout::Size;
    use xic::backend::Event;
    use xic::desktop::{Desktop, Options};
    use xic::input::bindings::key;
    use xic::render::scene::Scene;

    let mut desktop = Desktop::new(Options {
        demo: 20,
        alt_is_mod: false,
    });
    let (start, shown) = (Duration::from_secs(1), Duration::from_secs(2));
    desktop.handle(Event::Resized(Size { w: 2560, h: 1600 }), start);
    desktop.handle(Event::Modifiers(0x08), start);
    let mut scene = Scene::default();
    let mut step = |now| {
        for pressed in [true, false] {
            let code = key::TAB;
            desktop.handle(Event::Key { code, pressed }, now);
        }
        desktop.set_time(now);
        desktop.timeout();
        for _ in 0..2 {
            desktop.compose(&mut scene, |_, _, _, _| {});
        }
        scene.elements.len()
    };
    let without = step(start);
    for _ in 0..40 {
        step(shown);
    }
    let counted = allocations(|| {
        for _ in 0..40 {
            assert!(step(shown) > without, "the cards are drawn");
        }
    });
    assert_eq!(counted, 0);
}

/// Counts the server's work for one drawn frame: attach, damage, ask for a
/// callback, commit, and the callback being fired.
fn draw(server: &mut EventLoop, client: &mut TestClient, surface: u32, buffer: u32) -> usize {
    client.seen.clear();
    client.attach(surface, Some(buffer));
    client.send(|out| wl_surface::req::damage_buffer(out, surface, 0, 0, 4, 4));
    let callback = client.frame(surface);
    client.commit(surface);
    client.conn.flush().unwrap();
    let counted = allocations(|| {
        while server.turn(Some(Duration::ZERO)).unwrap() > 0 {}
        server.frame();
    });
    client.pump(server);
    assert!(
        client.seen.contains(&Seen::Done(callback)),
        "{:?}",
        client.seen
    );
    counted
}

#[test]
fn drawing_a_frame_allocates_nothing() {
    let mut server = EventLoop::headless(Settings::default());
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let graphics: Graphics = client.graphics();
    let (surface, first) = client.window(graphics);
    let second = client.buffer(graphics);
    client.show(&mut server, surface, true);
    let mut round = |n: usize| draw(&mut server, &mut client, surface, [second, first][n % 2]);
    (0..4).for_each(|n| {
        round(n);
    });
    let counted: usize = (0..200).map(round).sum();
    assert_eq!(counted, 0);
}

/// A real client drawing into the nested window: its commit, the scene, and
/// the copy of its pixels.
#[test]
fn showing_a_clients_frame_allocates_nothing() {
    use xic::desktop::Options;

    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = host::Host::start((320, 200), options);
    host.pump(&mut server);
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let s = client.shell();
    let window = client.open_window(&mut server, s);
    let buffers = [client.buffer(s.graphics), client.buffer(s.graphics)];
    host.pump(&mut server);
    host.counter = |run| allocations(run);
    let mut round = |n: usize| {
        client.seen.clear();
        client.attach(window.surface, Some(buffers[n % 2]));
        client.send(|out| wl_surface::req::damage_buffer(out, window.surface, 0, 0, 4, 4));
        client.frame(window.surface);
        client.commit(window.surface);
        client.conn.flush().unwrap();
        let counted = host.pump_counted(&mut server);
        client.pump(&mut server);
        counted
    };
    (0..6).for_each(|n| {
        round(n);
    });
    let counted: usize = (0..100).map(round).sum();
    assert_eq!(counted, 0);
}

/// Two commits that wait for their time, one behind the other, and take
/// effect.
#[test]
fn commits_that_wait_allocate_nothing() {
    let mut server = client::screen();
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let s = client.shell();
    let timing = client.bound("wp_commit_timing_manager_v1");
    let window = client.open_window(&mut server, s);
    let child = client.surface(s.graphics);
    client.subsurface(s.graphics, child, window.surface);
    let picture = client.buffer(s.graphics);
    client.attach(child, Some(picture));
    let timer = client.timer(timing, window.surface);
    let buffers = [client.buffer(s.graphics), client.buffer(s.graphics)];
    client.pump(&mut server);
    let step = Duration::from_millis(10);
    let mut now = Duration::ZERO;
    let mut round = |n: usize| {
        client.seen.clear();
        now += step;
        for buffer in [buffers[n % 2], buffers[(n + 1) % 2]] {
            client.frame(child);
            client.commit(child);
            client.attach(window.surface, Some(buffer));
            client.frame(window.surface);
            client.timestamp(timer, now);
            client.commit(window.surface);
        }
        client.conn.flush().unwrap();
        let mut counted = allocations(|| while server.turn(Some(Duration::ZERO)).unwrap() > 0 {});
        assert_eq!(client.waiting(&server), 2);
        counted += allocations(|| {
            server.advance(step);
            server.frame();
        });
        assert_eq!(client.waiting(&server), 0);
        client.pump(&mut server);
        counted
    };
    (0..6).for_each(|n| {
        round(n);
    });
    let counted: usize = (0..100).map(round).sum();
    assert_eq!(counted, 0);
}
