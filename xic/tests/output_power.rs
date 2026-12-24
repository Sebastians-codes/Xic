//! Displays switched off while the user is away, and what lights them again.

mod client;

use client::{Seen, Shell, TestClient, screen};
use layout::{MonitorId, Point, Size};
use wire::proto::zwlr_output_power_v1 as power;
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Motion;

/// A trusted client with a control of the one display.
fn shell(server: &mut EventLoop) -> (TestClient, Shell, u32) {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let output = c.bound("wl_output");
    let control = c.output_power(output);
    c.roundtrip(server);
    (c, s, control)
}

/// What a control said since the start: on or off.
fn said(c: &TestClient, control: u32) -> Vec<bool> {
    let of = |s: &Seen| match s {
        Seen::Hold(o, on) if *o == control => Some(*on),
        _ => None,
    };
    c.seen.iter().filter_map(of).collect()
}

fn switched_off(server: &mut EventLoop) -> (TestClient, u32) {
    let (mut c, _, control) = shell(server);
    c.switch(control, false);
    c.roundtrip(server);
    assert_eq!(said(&c, control), [true, false]);
    (c, control)
}

#[test]
fn a_display_is_switched_off_and_on_and_all_who_asked_are_told() {
    let mut server = screen();
    let (mut a, _, first) = shell(&mut server);
    let (mut b, _, second) = shell(&mut server);
    a.switch(first, false);
    a.roundtrip(&mut server);
    b.roundtrip(&mut server);
    assert_eq!(
        (said(&a, first), said(&b, second)),
        (vec![true, false], vec![true, false])
    );
    // Off again is no news.
    b.switch(second, false);
    b.switch(second, true);
    b.roundtrip(&mut server);
    a.roundtrip(&mut server);
    assert_eq!(
        (said(&a, first), said(&b, second)),
        (vec![true, false, true], vec![true, false, true])
    );
}

/// Also with the shell gone: nobody is to sit before a dark screen.
#[test]
fn whatever_the_user_does_lights_it() {
    let motion = Motion {
        time: 1,
        by: [1, 0],
        raw: [1, 0],
    };
    for event in [
        Event::Key {
            code: 30,
            pressed: true,
        },
        Event::Pointer { x: 9, y: 9 },
        Event::Relative(motion),
    ] {
        let mut server = screen();
        let (mut c, control) = switched_off(&mut server);
        server.input(Input::Backend(event));
        c.roundtrip(&mut server);
        assert_eq!(said(&c, control), [true, false, true], "{event:?}");
    }
}

#[test]
fn a_dark_display_is_given_no_picture() {
    let mut server = screen();
    let (mut c, control) = switched_off(&mut server);
    assert_eq!(server.lit().count(), 0);
    c.switch(control, true);
    c.roundtrip(&mut server);
    assert_eq!(server.lit().count(), 1);
}

/// Before a suspend the shell waits for it, with the screen maybe dark.
#[test]
fn a_dark_display_holds_no_lock_up() {
    let mut server = screen();
    let (mut c, _) = switched_off(&mut server);
    let manager = c.bound("ext_session_lock_manager_v1");
    let lock = c.lock(manager);
    c.roundtrip(&mut server);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Locked(lock)), "{:?}", c.seen);
}

#[test]
fn a_control_of_a_display_that_is_gone_says_so_and_does_nothing() {
    let mut server = screen();
    let (make, model, serial) = config::ASUS;
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 2560, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    let (mut c, _, first) = shell(&mut server);
    // The one announced last.
    let named = |s: &Seen| match s {
        Seen::Global {
            name, interface, ..
        } if interface == "wl_output" => Some(*name),
        _ => None,
    };
    let last = c.seen.iter().filter_map(named).max().unwrap();
    let output = c.bind(last, "wl_output", 4);
    let second = c.output_power(output);
    // One goes dark, the other goes on.
    c.switch(second, false);
    c.roundtrip(&mut server);
    assert_eq!(server.lit().collect::<Vec<_>>(), [0]);
    server.input(Input::Unplug(1));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::HeadGone(second)), "{:?}", c.seen);
    c.switch(second, false);
    c.roundtrip(&mut server);
    assert_eq!((c.error(), said(&c, first)), (None, vec![true]));
}

#[test]
fn rejects_a_mode_there_is_not() {
    let mut server = screen();
    let (mut c, _, control) = shell(&mut server);
    c.send(|out| power::req::set_mode(out, control, 2));
    c.roundtrip(&mut server);
    assert_eq!(c.error(), Some((control, power::error::INVALID_MODE)));
}

#[test]
fn rejects_more_controls_than_anyone_needs() {
    let mut server = screen();
    let (mut c, _, _) = shell(&mut server);
    let output = c.bound("wl_output");
    for _ in 0..64 {
        c.output_power(output);
    }
    c.pump(&mut server);
    assert!(c.error().is_some());
}

/// Whoever may switch displays off can keep the user from seeing anything.
#[test]
fn only_what_xic_starts_may() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let offered = |s: &Seen| format!("{s:?}").contains("zwlr_output_power_manager_v1");
    assert!(!c.seen.iter().any(offered));
}
