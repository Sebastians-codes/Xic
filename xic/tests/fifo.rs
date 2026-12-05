//! `fifo-v1` over the wire: a commit that waits does so until a refresh has
//! cleared the barrier before it, and every refusal.

mod client;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::{wl_surface, wp_fifo_manager_v1, wp_fifo_v1};
use xic::event_loop::EventLoop;

struct Queue {
    server: EventLoop,
    c: TestClient,
    s: Shell,
    window: Window,
    manager: u32,
    fifo: u32,
    /// Where in what the client saw each sync was asked.
    asked: Vec<(u32, usize)>,
}

fn queue() -> Queue {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let manager = c.bound("wp_fifo_manager_v1");
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    let fifo = c.fifo(manager, window.surface);
    server.frame();
    c.roundtrip(&mut server);
    Queue {
        server,
        c,
        s,
        window,
        manager,
        fifo,
        asked: Vec::new(),
    }
}

impl Queue {
    /// Commits a barrier behind the one before and returns a sync after it.
    fn sync(&mut self) -> u32 {
        let callback = self.c.sync();
        self.asked.push((callback, self.c.seen.len()));
        callback
    }

    fn commit(&mut self) -> u32 {
        self.c.barrier(self.fifo, true);
        self.c.commit(self.window.surface);
        self.sync()
    }

    /// Whether `callback`, asked as the latest of its id, is done: ids come
    /// round again.
    fn done(&mut self, callback: u32) -> bool {
        self.c.pump(&mut self.server);
        let asked = self
            .asked
            .iter()
            .rfind(|a| a.0 == callback)
            .expect("asked")
            .1;
        self.c.seen[asked..].contains(&Seen::Done(callback))
    }

    fn refused_with(mut self, code: u32) {
        self.c.pump(&mut self.server);
        let error = self.c.error().map(|(_, code)| code);
        assert_eq!(error, Some(code), "{:?}", self.c.seen);
    }
}

#[test]
fn each_queued_commit_waits_for_a_refresh_after_the_one_before() {
    let mut q = queue();
    let (first, second, third) = (q.commit(), q.commit(), q.commit());
    assert!(q.done(first), "nothing stood before it");
    assert!(!q.done(second));
    q.server.frame();
    assert!(q.done(second));
    assert!(!q.done(third), "one a refresh");
    q.server.frame();
    assert!(q.done(third));
}

/// A client drawing where nobody sees stops, as it does without frame
/// callbacks.
#[test]
fn a_client_with_nothing_in_sight_waits_until_it_is_shown() {
    let mut q = queue();
    let first = q.commit();
    assert!(q.done(first));
    q.server.set_shown(q.c.id, q.window.surface, false);
    let second = q.commit();
    for _ in 0..3 {
        assert!(!q.done(second), "drawn though out of sight");
        q.server.frame();
    }
    q.server.set_shown(q.c.id, q.window.surface, true);
    q.server.frame();
    assert!(q.done(second));
}

/// Holding the client would stop what is in sight as well.
#[test]
fn a_hidden_surface_does_not_hold_a_client_with_another_in_sight() {
    let mut q = queue();
    let first = q.commit();
    assert!(q.done(first));
    q.c.open_window(&mut q.server, q.s);
    q.server.set_shown(q.c.id, q.window.surface, false);
    let second = q.commit();
    assert!(q.done(second));
}

#[test]
fn a_commit_without_a_wish_to_wait_does_not() {
    let mut q = queue();
    q.commit();
    q.c.barrier(q.fifo, false);
    q.c.commit(q.window.surface);
    let after = q.sync();
    assert!(q.done(after));
}

#[test]
fn a_surface_has_one_fifo_object_at_a_time() {
    let mut q = queue();
    let (fifo, surface) = (q.fifo, q.window.surface);
    q.c.send(|out| wp_fifo_v1::req::destroy(out, fifo));
    q.c.fifo(q.manager, surface);
    q.c.roundtrip(&mut q.server);
    q.c.fifo(q.manager, surface);
    q.refused_with(wp_fifo_manager_v1::error::ALREADY_EXISTS);
}

#[test]
fn a_barrier_on_a_destroyed_surface_is_refused() {
    let mut q = queue();
    let surface = q.c.surface(q.s.graphics);
    let fifo = q.c.fifo(q.manager, surface);
    q.c.send(|out| wl_surface::req::destroy(out, surface));
    q.c.barrier(fifo, false);
    q.refused_with(wp_fifo_v1::error::SURFACE_DESTROYED);
}
