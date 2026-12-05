//! `commit-timing-v1` and `tearing-control-v1` over the wire: a commit waits
//! for its time, the tearing hint is kept, and every refusal.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::{wl_surface, wp_commit_timer_v1, wp_commit_timing_manager_v1};
use wire::proto::{wp_tearing_control_manager_v1, wp_tearing_control_v1};
use xic::event_loop::EventLoop;

struct Timed {
    server: EventLoop,
    c: TestClient,
    s: Shell,
    window: Window,
    timing: u32,
    tearing: u32,
    /// Where in what the client saw each sync was asked.
    asked: Vec<(u32, usize)>,
}

fn timed() -> Timed {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let timing = c.bound("wp_commit_timing_manager_v1");
    let tearing = c.bound("wp_tearing_control_manager_v1");
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    Timed {
        server,
        c,
        s,
        window,
        timing,
        tearing,
        asked: Vec::new(),
    }
}

impl Timed {
    fn sync(&mut self) -> u32 {
        let callback = self.c.sync();
        self.asked.push((callback, self.c.seen.len()));
        callback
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

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn a_commit_waits_for_the_time_it_names_and_the_loop_wakes_for_it() {
    let mut t = timed();
    let timer = t.c.timer(t.timing, t.window.surface);
    // The headless clock starts at zero.
    t.c.timestamp(timer, ms(50));
    t.c.commit(t.window.surface);
    let after = t.sync();
    assert!(!t.done(after));
    assert_eq!(t.server.sleep_limit(), Some(ms(50)));
    t.server.advance(ms(49));
    assert!(!t.done(after), "not a moment early");
    t.server.advance(ms(1));
    assert!(t.done(after));
    assert_eq!(t.server.server().commit_deadline(), None, "nothing waits");
}

#[test]
fn a_time_already_past_holds_nothing() {
    let mut t = timed();
    let timer = t.c.timer(t.timing, t.window.surface);
    t.server.advance(ms(10));
    t.c.timestamp(timer, ms(5));
    t.c.commit(t.window.surface);
    let after = t.sync();
    assert!(t.done(after));
}

#[test]
fn each_wrong_timestamp_is_its_protocol_error() {
    use wp_commit_timer_v1::error;
    let mut t = timed();
    let timer = t.c.timer(t.timing, t.window.surface);
    t.c.send(|out| wp_commit_timer_v1::req::set_timestamp(out, timer, 0, 1, 1_000_000_000));
    t.refused_with(error::INVALID_TIMESTAMP);

    let mut t = timed();
    let timer = t.c.timer(t.timing, t.window.surface);
    t.c.timestamp(timer, ms(1));
    t.c.timestamp(timer, ms(2));
    t.refused_with(error::TIMESTAMP_EXISTS);

    let mut t = timed();
    let surface = t.c.surface(t.s.graphics);
    let timer = t.c.timer(t.timing, surface);
    t.c.send(|out| wl_surface::req::destroy(out, surface));
    t.c.timestamp(timer, ms(1));
    t.refused_with(error::SURFACE_DESTROYED);

    let mut t = timed();
    t.c.timer(t.timing, t.window.surface);
    t.c.timer(t.timing, t.window.surface);
    t.refused_with(wp_commit_timing_manager_v1::error::COMMIT_TIMER_EXISTS);
}

#[test]
fn the_tearing_hint_is_kept_from_its_commit_until_its_object_goes() {
    use wp_tearing_control_v1::presentation_hint::ASYNC;
    let mut t = timed();
    let control = t.c.tearing(t.tearing, t.window.surface);
    t.c.send(|out| wp_tearing_control_v1::req::set_presentation_hint(out, control, ASYNC));
    t.c.roundtrip(&mut t.server);
    assert!(!t.server.dump().contains("tearing:"), "not committed yet");
    t.c.commit(t.window.surface);
    t.c.roundtrip(&mut t.server);
    let wanted = format!("tearing:{}", t.window.surface);
    assert!(t.server.dump().contains(&wanted), "{}", t.server.dump());
    t.c.send(|out| wp_tearing_control_v1::req::destroy(out, control));
    t.c.commit(t.window.surface);
    t.c.roundtrip(&mut t.server);
    assert!(!t.server.dump().contains("tearing:"));
}

#[test]
fn a_surface_has_one_tearing_object_and_two_hints() {
    let mut t = timed();
    t.c.tearing(t.tearing, t.window.surface);
    t.c.tearing(t.tearing, t.window.surface);
    t.refused_with(wp_tearing_control_manager_v1::error::TEARING_CONTROL_EXISTS);

    let mut t = timed();
    let control = t.c.tearing(t.tearing, t.window.surface);
    t.c.send(|out| wp_tearing_control_v1::req::set_presentation_hint(out, control, 2));
    t.c.pump(&mut t.server);
    assert!(t.c.error().is_some());
}

/// Nothing in sight: a time that has come moves nothing on, and nothing wakes
/// for it.
#[test]
fn a_timed_commit_of_a_client_out_of_sight_waits_until_it_is_shown() {
    let mut t = timed();
    t.server.set_shown(t.c.id, t.window.surface, false);
    let timer = t.c.timer(t.timing, t.window.surface);
    t.c.timestamp(timer, ms(5));
    t.c.commit(t.window.surface);
    let after = t.sync();
    assert!(!t.done(after));
    t.server.advance(ms(50));
    assert!(!t.done(after), "drawn though out of sight");
    assert_eq!(t.server.server().commit_deadline(), None);
    t.server.set_shown(t.c.id, t.window.surface, true);
    assert!(t.done(after));
}
