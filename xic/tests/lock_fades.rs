//! What covers a locked screen fading in over the desktop and out from over
//! it: the locker is told only once the desktop is out of sight, and its
//! last picture is in nobody's way.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window};
use layout::Size;
use xic::backend::Event;
use xic::config;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const SCREEN: (i32, i32) = (200, 120);
const BLUE: u32 = 0x00_0000ff;
const RED: u32 = 0x00_ff0000;
const FRAME: Duration = Duration::from_millis(16);

/// How long a cover takes.
fn whole() -> Duration {
    Duration::from_millis(config::FADE_MS).mul_f32(config::LOCK_FADE)
}

struct Locker {
    c: TestClient,
    s: Shell,
}

/// A screen with one window, at rest, and a locker that has asked for nothing.
fn setup() -> (EventLoop, TestClient, Window, Locker) {
    let mut server = EventLoop::headless(Settings::default());
    let (w, h) = SCREEN;
    server.input(Input::Backend(Event::Resized(Size { w, h })));
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let s = app.shell();
    app.pointer(s);
    let window = app.open_window(&mut server, s);
    // All of its place, so that the pointer finds it.
    let (size, _) = app.told(window);
    let buffer = app.painted(s.graphics, size, RED);
    app.attach(window.surface, Some(buffer));
    app.commit(window.surface);
    app.roundtrip(&mut server);
    set(&mut server, "animations", "on");
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    (server, app, window, Locker { c, s })
}

fn set(server: &mut EventLoop, key: &str, value: &str) {
    server.input(Input::Set {
        key: key.into(),
        value: value.into(),
    });
}

impl Locker {
    fn ask(&mut self, server: &mut EventLoop) -> u32 {
        let manager = self.c.bound("ext_session_lock_manager_v1");
        let lock = self.c.lock(manager);
        self.c.roundtrip(server);
        lock
    }

    /// Puts a blue surface over the screen.
    fn cover(&mut self, server: &mut EventLoop, lock: u32) -> (u32, u32) {
        let surface = self.c.surface(self.s.graphics);
        let output = self.c.bound("wl_output");
        let cover = self.c.lock_surface(lock, surface, output);
        self.c.roundtrip(server);
        let (serial, size) = self.c.cover(cover);
        self.c.ack_cover(cover, serial);
        let buffer = self.c.painted(self.s.graphics, size, BLUE);
        self.c.attach(surface, Some(buffer));
        self.c.commit(surface);
        self.c.roundtrip(server);
        (cover, surface)
    }

    fn told(&self, lock: u32) -> bool {
        self.c.seen.contains(&Seen::Locked(lock))
    }

    /// Locks the screen, up to its being told.
    fn lock(&mut self, server: &mut EventLoop) -> (u32, u32, u32) {
        let lock = self.ask(server);
        let (cover, surface) = self.cover(server, lock);
        settle(server, &mut self.c);
        assert!(self.told(lock));
        (lock, cover, surface)
    }
}

fn frame(server: &mut EventLoop, c: &mut TestClient) {
    server.advance(FRAME);
    server.input(Input::Backend(Event::Covered));
    server.input(Input::Frame);
    c.pump(server);
}

/// The middle of the screen.
fn middle(server: &mut EventLoop) -> u32 {
    let (_, pixels) = server.picture();
    pixels[(SCREEN.0 / 2 + SCREEN.1 / 2 * SCREEN.0) as usize] & 0x00ff_ffff
}

/// How blue it is.
fn blue(server: &mut EventLoop) -> u32 {
    middle(server) & 0xff
}

/// Frames until nothing moves, and two more; how blue the screen was at each.
fn settle(server: &mut EventLoop, c: &mut TestClient) -> Vec<u32> {
    let mut seen = Vec::new();
    for _ in 0..200 {
        if !server.desktop().animating() {
            break;
        }
        frame(server, c);
        seen.push(blue(server));
    }
    assert!(!server.desktop().animating(), "nothing is left to wake for");
    frame(server, c);
    frame(server, c);
    seen
}

#[test]
fn the_desktop_stays_until_the_locker_has_drawn_and_nobody_is_told() {
    let (mut server, _app, _, mut locker) = setup();
    let desktop = middle(&mut server);
    assert_ne!(desktop, config::LOCK_BLANK);
    let lock = locker.ask(&mut server);
    for _ in 0..5 {
        frame(&mut server, &mut locker.c);
        assert_eq!(middle(&mut server), desktop);
        assert!(!locker.told(lock));
    }
    assert!(server.server().locked(), "input is the locker's already");
}

#[test]
fn the_cover_fades_in_and_the_locker_is_told_once_it_is_all_there() {
    let (mut server, _app, _, mut locker) = setup();
    let lock = locker.ask(&mut server);
    locker.cover(&mut server, lock);
    let mut seen = Vec::new();
    while !locker.told(lock) {
        assert!(seen.len() < 100, "never told: {seen:?}");
        frame(&mut server, &mut locker.c);
        seen.push(middle(&mut server));
    }
    let between = seen.iter().filter(|&&p| p != BLUE).count();
    assert!(between > 5, "{seen:x?}");
    assert_eq!(seen.last(), Some(&BLUE), "told with nothing else in sight");
    let took = FRAME * between as u32;
    assert!(took <= whole() + 2 * FRAME, "{took:?}");
    settle(&mut server, &mut locker.c);
    assert_eq!(middle(&mut server), BLUE);
}

#[test]
fn a_locker_that_draws_nothing_leaves_a_blank_after_a_while() {
    let (mut server, _app, _, mut locker) = setup();
    let lock = locker.ask(&mut server);
    let before = config::LOCK_WAIT.as_millis() / FRAME.as_millis() - 2;
    for _ in 0..before {
        frame(&mut server, &mut locker.c);
    }
    assert!(!locker.told(lock) && middle(&mut server) != config::LOCK_BLANK);
    settle(&mut server, &mut locker.c);
    assert_eq!(middle(&mut server), config::LOCK_BLANK);
    assert!(locker.told(lock));
}

#[test]
fn a_locker_that_dies_as_the_cover_comes_leaves_nothing_to_see() {
    let (mut server, _app, _, mut locker) = setup();
    let lock = locker.ask(&mut server);
    locker.cover(&mut server, lock);
    frame(&mut server, &mut locker.c);
    assert_ne!(middle(&mut server), config::LOCK_BLANK);
    drop(locker);
    let mut other = TestClient::connect(&mut server);
    other.get_registry();
    other.roundtrip(&mut server);
    assert!(server.server().locked());
    assert_eq!(middle(&mut server), config::LOCK_BLANK);
}

#[test]
fn an_unlocked_screen_is_in_use_while_a_picture_of_the_cover_goes() {
    let (mut server, mut app, window, mut locker) = setup();
    let desktop = middle(&mut server);
    let (lock, cover, _) = locker.lock(&mut server);
    app.seen.clear();
    locker.c.unlock(lock);
    locker.c.destroy_cover(cover);
    locker.c.roundtrip(&mut server);
    assert!(!server.server().locked());
    assert_eq!(server.server().remains().len(), 1);
    assert_eq!(middle(&mut server), BLUE, "it goes from what was there");
    // The locker ends with that.
    drop(locker);
    server.input(Input::Backend(Event::Pointer { x: 10, y: 10 }));
    app.roundtrip(&mut server);
    let on = |s: &Seen| matches!(s, Seen::Pointed { surface, .. } if *surface == window.surface);
    assert!(app.seen.iter().any(on), "{:?}", app.seen);
    let seen = settle(&mut server, &mut app);
    assert!(seen.len() > 5, "{seen:?}");
    assert!(seen.is_sorted_by(|a, b| a >= b), "{seen:?}");
    assert_eq!(middle(&mut server), desktop);
    assert!(server.server().remains().is_empty());
}

#[test]
fn a_lock_asked_for_as_the_last_one_goes_starts_from_the_desktop() {
    let (mut server, _app, _, mut locker) = setup();
    let desktop = middle(&mut server);
    let (lock, cover, _) = locker.lock(&mut server);
    locker.c.unlock(lock);
    locker.c.destroy_cover(cover);
    locker.c.roundtrip(&mut server);
    frame(&mut server, &mut locker.c);
    let again = locker.ask(&mut server);
    assert_eq!(middle(&mut server), desktop);
    assert!(server.server().remains().is_empty());
    locker.cover(&mut server, again);
    settle(&mut server, &mut locker.c);
    assert!(locker.told(again));
    assert_eq!(middle(&mut server), BLUE);
    assert_eq!(locker.c.error(), None);
}

#[test]
fn a_display_that_is_off_holds_nothing_up() {
    let (mut server, _app, _, mut locker) = setup();
    let lock = locker.ask(&mut server);
    server.input(Input::Backend(Event::Dark));
    // As the locker's own program would ask: nothing is lit any more.
    locker.cover(&mut server, lock);
    settle(&mut server, &mut locker.c);
    assert!(locker.told(lock));
}

#[test]
fn a_cover_over_a_blank_comes_too_and_its_locker_need_not_wait() {
    let (mut server, _app, _, mut locker) = setup();
    server.cover();
    let lock = locker.ask(&mut server);
    locker.cover(&mut server, lock);
    let mut seen = Vec::new();
    for _ in 0..4 {
        frame(&mut server, &mut locker.c);
        seen.push(blue(&mut server));
    }
    assert!(seen.is_sorted() && seen[0] < 255, "{seen:?}");
    assert!(locker.told(lock), "nothing of the desktop is in sight");
    settle(&mut server, &mut locker.c);
    assert_eq!(middle(&mut server), BLUE);
}

#[test]
fn without_animations_both_are_at_once() {
    let (mut server, _app, _, mut locker) = setup();
    set(&mut server, "animations", "off");
    let desktop = middle(&mut server);
    let lock = locker.ask(&mut server);
    assert_eq!(middle(&mut server), config::LOCK_BLANK);
    let (cover, _) = locker.cover(&mut server, lock);
    assert_eq!(middle(&mut server), BLUE);
    frame(&mut server, &mut locker.c);
    assert!(locker.told(lock));
    locker.c.unlock(lock);
    locker.c.destroy_cover(cover);
    locker.c.roundtrip(&mut server);
    assert_eq!(middle(&mut server), desktop);
    assert!(server.server().remains().is_empty());
}
