//! Commits that wait: each holds back its own surface and what must come
//! after it there, and nothing else of the client.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::{Iface, wl_subsurface, wl_surface, xdg_surface, xdg_toplevel, xdg_wm_base};
use xic::event_loop::EventLoop;

struct Waiting {
    server: EventLoop,
    c: TestClient,
    s: Shell,
    window: Window,
    timing: u32,
    timer: u32,
}

/// A window that names times for its commits. The headless clock starts at
/// zero.
fn waiting() -> Waiting {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let timing = c.bound("wp_commit_timing_manager_v1");
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    let timer = c.timer(timing, window.surface);
    c.pump(&mut server);
    c.seen.clear();
    Waiting {
        server,
        c,
        s,
        window,
        timing,
        timer,
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

impl Waiting {
    /// A commit of the window for `time`, with a new buffer.
    fn commit_at(&mut self, time: u64) -> u32 {
        let buffer = self.c.buffer(self.s.graphics);
        self.c.attach(self.window.surface, Some(buffer));
        self.c.timestamp(self.timer, ms(time));
        self.c.commit(self.window.surface);
        buffer
    }

    /// How many commits wait once all that was sent is read.
    fn wait(&mut self) -> usize {
        self.c.pump(&mut self.server);
        assert_eq!(self.c.error(), None, "{:?}", self.c.seen);
        self.c.waiting(&self.server)
    }

    fn advance(&mut self, by: u64) -> usize {
        self.server.advance(ms(by));
        self.wait()
    }

    fn saw(&self, seen: Seen) -> bool {
        self.c.seen.contains(&seen)
    }
}

/// Whether a window's frame callback is answered and its buffer changed while
/// another window of the same client has a commit waiting.
#[test]
fn another_window_goes_on_while_one_waits() {
    let mut w = waiting();
    let other = w.c.open_window(&mut w.server, w.s);
    w.c.seen.clear();
    w.commit_at(50);
    let callback = w.c.frame(other.surface);
    w.c.commit(other.surface);
    let answer = w.c.sync();
    w.c.pump(&mut w.server);
    assert!(w.saw(Seen::Done(answer)), "it is not answered");
    w.server.frame();
    w.c.pump(&mut w.server);
    assert!(
        w.saw(Seen::Done(callback)),
        "the other window is held as well"
    );
}

#[test]
fn commits_of_one_surface_take_effect_in_the_order_they_were_made() {
    let mut w = waiting();
    w.commit_at(50);
    // Without a time of its own it still comes after.
    let callback = w.c.frame(w.window.surface);
    w.c.commit(w.window.surface);
    assert_eq!(w.wait(), 2);
    w.server.frame();
    assert_eq!(w.advance(49), 2);
    assert!(!w.saw(Seen::Done(callback)));
    assert_eq!(w.advance(1), 0);
    w.server.frame();
    w.c.pump(&mut w.server);
    assert!(w.saw(Seen::Done(callback)));
}

/// What a synchronized subsurface committed belongs to its parent's next
/// commit, which waits here, and not to the one after.
#[test]
fn a_synchronized_subsurface_follows_its_parents_waiting_commit() {
    let mut w = waiting();
    let child = w.c.surface(w.s.graphics);
    w.c.subsurface(w.s.graphics, child, w.window.surface);
    let mut callbacks = Vec::new();
    for time in [50, 60] {
        let buffer = w.c.buffer(w.s.graphics);
        w.c.attach(child, Some(buffer));
        callbacks.push(w.c.frame(child));
        w.c.commit(child);
        w.commit_at(time);
    }
    assert_eq!(w.wait(), 2);
    w.server.frame();
    let mut done = [false; 2];
    for (step, now) in [(50, [true, false]), (10, [true, true])] {
        w.advance(step);
        w.server.frame();
        w.c.pump(&mut w.server);
        for (done, callback) in done.iter_mut().zip(&callbacks) {
            *done = w.saw(Seen::Done(*callback));
        }
        assert_eq!(done, now);
    }
}

#[test]
fn a_buffer_destroyed_while_its_commit_waits_harms_nothing() {
    let mut w = waiting();
    let buffer = w.commit_at(50);
    w.c.destroy_buffer(buffer);
    assert_eq!(w.wait(), 1);
    assert_eq!(w.advance(50), 0);
    w.server.frame();
    assert_eq!(w.wait(), 0);
}

#[test]
fn what_a_later_commit_asked_for_does_not_come_early() {
    let mut w = waiting();
    let (xdg, toplevel) = (w.window.xdg, w.window.toplevel);
    let limits = |w: &Waiting| w.server.dump().contains("300x200");
    w.commit_at(50);
    w.c.send(|out| xdg_toplevel::req::set_min_size(out, toplevel, 300, 200));
    w.c.send(|out| xdg_surface::req::set_window_geometry(out, xdg, 0, 0, 300, 200));
    let before = w.server.dump();
    assert_eq!(w.wait(), 1);
    assert_eq!(w.advance(50), 0);
    assert!(!limits(&w), "asked after the commit:\n{}", w.server.dump());
    w.c.commit(w.window.surface);
    assert_eq!(w.wait(), 0);
    assert_ne!(w.server.dump(), before);
}

#[test]
fn a_surface_destroyed_takes_its_waiting_commits_along() {
    let mut w = waiting();
    let surface = w.c.surface(w.s.graphics);
    let timer = w.c.timer(w.timing, surface);
    let buffer = w.c.buffer(w.s.graphics);
    w.c.attach(surface, Some(buffer));
    w.c.timestamp(timer, ms(50));
    w.c.commit(surface);
    assert_eq!(w.wait(), 1);
    assert!(!w.saw(Seen::Released(buffer)));
    w.c.send(|out| wl_surface::req::destroy(out, surface));
    assert_eq!(w.wait(), 0);
    assert!(w.saw(Seen::Released(buffer)), "{:?}", w.c.seen);
    assert_eq!(w.server.server().commit_deadline(), None);
}

#[test]
fn a_window_closed_does_not_come_back_with_a_commit_that_waited() {
    let mut w = waiting();
    let buffer = w.commit_at(50);
    let window = w.window;
    w.c.destroy_toplevel(window);
    assert_eq!(w.wait(), 0);
    assert!(w.saw(Seen::Released(buffer)));
    assert_eq!(w.advance(50), 0);
}

/// Whether it may become a window goes by what was committed before.
#[test]
fn a_role_is_given_only_after_the_commits_before_it() {
    for with_buffer in [false, true] {
        let mut w = waiting();
        let surface = w.c.surface(w.s.graphics);
        let timer = w.c.timer(w.timing, surface);
        if with_buffer {
            let buffer = w.c.buffer(w.s.graphics);
            w.c.attach(surface, Some(buffer));
        }
        w.c.timestamp(timer, ms(50));
        w.c.commit(surface);
        let xdg = w.c.new_object(Iface::XdgSurface);
        let base = w.s.base;
        w.c.send(|out| xdg_wm_base::req::get_xdg_surface(out, base, xdg, surface));
        let after = w.c.sync();
        assert_eq!(w.wait(), 1);
        assert!(!w.saw(Seen::Done(after)), "it is read on");
        assert_eq!(
            w.server.turn(Some(Duration::ZERO)).unwrap(),
            0,
            "no spinning"
        );
        w.server.advance(ms(50));
        w.c.pump(&mut w.server);
        let refused = w.c.error().map(|(_, code)| code);
        match with_buffer {
            true => assert_eq!(
                refused,
                Some(xdg_wm_base::error::INVALID_SURFACE_STATE),
                "{:?}",
                w.c.seen
            ),
            false => {
                assert_eq!(refused, None);
                assert!(w.saw(Seen::Done(after)));
            }
        }
    }
}

#[test]
fn a_subsurface_goes_its_own_way_only_after_its_parents_waiting_commit() {
    let mut w = waiting();
    let child = w.c.surface(w.s.graphics);
    let sub = w.c.subsurface(w.s.graphics, child, w.window.surface);
    let callback = w.c.frame(child);
    let buffer = w.c.buffer(w.s.graphics);
    w.c.attach(child, Some(buffer));
    w.c.commit(child);
    w.commit_at(50);
    w.c.send(|out| wl_subsurface::req::set_desync(out, sub));
    w.c.commit(child);
    assert_eq!(w.wait(), 1);
    w.server.frame();
    w.c.pump(&mut w.server);
    assert!(!w.saw(Seen::Done(callback)), "its state came early");
    assert_eq!(w.advance(50), 0);
    w.server.frame();
    w.c.pump(&mut w.server);
    assert!(w.saw(Seen::Done(callback)));
}
