//! A locker is told the screen is locked only once every monitor has shown a
//! picture of it covered.

mod client;

use client::{Seen, Shell, TestClient};
use layout::{MonitorId, Point, Size};
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const LEFT: Size = Size { w: 1000, h: 600 };

fn beside() -> Plug {
    let (make, model, serial) = config::ASUS;
    Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: LEFT.w, y: 0 },
        scale: 120,
        refresh: 60_000,
    }
}

/// Two monitors and a locker that has asked for the lock.
fn asking() -> (EventLoop, TestClient, u32) {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(LEFT)));
    server.plug_monitor(beside());
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let _: Shell = c.shell();
    let manager = c.bound("ext_session_lock_manager_v1");
    let lock = c.lock(manager);
    c.roundtrip(&mut server);
    (server, c, lock)
}

/// The cover of monitor `number` was drawn and a frame of it shown.
fn shows(server: &mut EventLoop, number: u32) {
    for event in [Event::Covered, Event::Frame] {
        server.input(match number {
            0 => Input::Backend(event),
            _ => Input::Monitor(number, event),
        });
    }
}

#[test]
fn one_monitor_showing_the_cover_is_not_enough() {
    let (mut server, mut c, lock) = asking();
    shows(&mut server, 0);
    c.roundtrip(&mut server);
    assert!(!c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
    shows(&mut server, 1);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
}

#[test]
fn a_monitor_unplugged_before_it_showed_the_cover_holds_nothing_up() {
    let (mut server, mut c, lock) = asking();
    shows(&mut server, 0);
    server.input(Input::Unplug(1));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
}

#[test]
fn a_monitor_plugged_in_while_the_locker_waits_has_to_show_it_too() {
    let (mut server, mut c, lock) = asking();
    shows(&mut server, 1);
    let mut third = beside();
    (third.number, third.connector) = (2, "DP-2".to_owned());
    third.origin = Point { x: 1600, y: 0 };
    server.plug_monitor(third);
    shows(&mut server, 0);
    c.roundtrip(&mut server);
    assert!(!c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
    shows(&mut server, 2);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
}

#[test]
fn a_monitor_plugged_back_has_shown_nothing_of_the_lock_yet() {
    let (mut server, mut c, lock) = asking();
    shows(&mut server, 1);
    server.input(Input::Unplug(1));
    server.plug_monitor(beside());
    shows(&mut server, 0);
    c.roundtrip(&mut server);
    assert!(!c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
}

/// The tty's display is taken from us, as on a terminal switch.
#[test]
fn a_cover_shown_before_the_display_was_taken_counts_no_longer() {
    let (mut server, mut c, lock) = asking();
    shows(&mut server, 1);
    server.input(Input::Monitor(1, Event::Darkened));
    shows(&mut server, 0);
    c.roundtrip(&mut server);
    assert!(!c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
    shows(&mut server, 1);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
}

/// The tty's primary display names the monitor the backend has of its own.
#[test]
fn the_backends_own_monitor_can_be_said_to_be_a_display() {
    let mut server = EventLoop::headless(Settings::default());
    let (make, model, serial) = config::PANEL;
    let panel = Plug {
        number: 0,
        connector: "eDP-2".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 2560, h: 1600 },
        origin: config::place(&MonitorId::new(make, model, serial)).unwrap(),
        scale: 120,
        refresh: 165_000,
    };
    server.plug_monitor(panel);
    server.plug_monitor(beside());
    let names: Vec<_> = server
        .desktop()
        .monitors()
        .map(|m| m.connector().to_owned())
        .collect();
    assert_eq!(names, ["eDP-2", "HDMI-A-1"]);
    assert_eq!(server.desktop().size(), Size { w: 2560, h: 1600 });
}
