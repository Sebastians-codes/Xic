//! What a client hears of a scroll beside how far: what did it, that it is
//! over, and when it and all other input happened.

mod client;
mod host;

use std::time::Duration;

use client::{Seen, Shell, TestClient, screen};
use host::Host;
use wire::proto::wl_pointer::axis_source::{FINGER, WHEEL};
use xic::backend::Event;
use xic::desktop::Options;
use xic::event_loop::{EventLoop, Input};
use xic::server::Motion;

fn send(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

/// A client with the pointer on its window, whose picture is at `(4, 4)`.
fn pointed() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.pointer(s);
    c.open_window(&mut server, s);
    send(&mut server, Event::Pointer { x: 4, y: 4 });
    c.roundtrip(&mut server);
    assert!(c.seen.iter().any(|e| matches!(e, Seen::Pointed { .. })));
    c.seen.clear();
    (server, c, s)
}

fn scroll(horizontal: bool, finger: bool) -> Event {
    Event::Axis {
        horizontal,
        value: 2560,
        v120: if finger { 0 } else { 120 },
        finger,
    }
}

/// What the client heard of sources and stops since last asked.
fn heard(server: &mut EventLoop, c: &mut TestClient) -> Vec<Seen> {
    c.roundtrip(server);
    let of = |e: &Seen| matches!(e, Seen::Source(_) | Seen::Stopped { .. });
    std::mem::take(&mut c.seen).into_iter().filter(of).collect()
}

const DOWN: Seen = Seen::Stopped { horizontal: false };
const ACROSS: Seen = Seen::Stopped { horizontal: true };

#[test]
fn accepts_the_stop_of_what_fingers_scrolled_in_one_frame() {
    let (mut server, mut c, _) = pointed();
    send(&mut server, scroll(false, true));
    send(&mut server, scroll(true, true));
    let by = Seen::Source(FINGER);
    assert_eq!(heard(&mut server, &mut c), [by.clone(), by.clone()]);
    let frames = c.timed.frames;
    send(&mut server, Event::AxisStop);
    assert_eq!(heard(&mut server, &mut c), [by.clone(), DOWN, ACROSS]);
    assert_eq!(c.timed.frames, frames + 1);
    // One way alone stops alone.
    send(&mut server, scroll(true, true));
    send(&mut server, Event::AxisStop);
    assert_eq!(heard(&mut server, &mut c), [by.clone(), by, ACROSS]);
}

#[test]
fn rejects_the_stop_of_what_no_finger_scrolled_there() {
    let (mut server, mut c, _) = pointed();
    send(&mut server, Event::AxisStop);
    assert_eq!(heard(&mut server, &mut c), []);
    send(&mut server, scroll(false, false));
    send(&mut server, Event::AxisStop);
    assert_eq!(heard(&mut server, &mut c), [Seen::Source(WHEEL)]);
    // The pointer went elsewhere between: that surface scrolls no more, and
    // coming back to it is no scroll.
    send(&mut server, scroll(false, true));
    send(&mut server, Event::Pointer { x: 900, y: 500 });
    send(&mut server, Event::Pointer { x: 4, y: 4 });
    send(&mut server, Event::AxisStop);
    assert_eq!(heard(&mut server, &mut c), [Seen::Source(FINGER)]);
}

#[test]
fn a_pointer_older_than_sources_hears_only_the_scroll() {
    let (mut server, mut c, s) = pointed();
    let (name, _) = {
        c.get_registry();
        c.roundtrip(&mut server);
        c.global("wl_seat").expect("a seat")
    };
    let seat = c.bind(name, "wl_seat", 4);
    c.pointer(Shell { seat, ..s });
    c.roundtrip(&mut server);
    c.seen.clear();
    send(&mut server, scroll(false, true));
    send(&mut server, Event::AxisStop);
    c.roundtrip(&mut server);
    let count = |wanted: fn(&Seen) -> bool| c.seen.iter().filter(|e| wanted(e)).count();
    assert_eq!(
        count(|e| matches!(e, Seen::Axis { .. })),
        2,
        "both pointers"
    );
    assert_eq!(count(|e| *e == DOWN), 1, "only the newer");
    // With the scroll and with the stop.
    assert_eq!(count(|e| matches!(e, Seen::Source(_))), 2, "only the newer");
}

/// What the host says does the scrolling is passed on, and that it is over.
#[test]
fn fingers_on_the_hosts_touchpad_are_fingers_to_our_clients() {
    let (mut host, mut server) = Host::start((400, 300), Options::default());
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.pointer(s);
    let window = c.open_window(&mut server, s);
    for _ in 0..3 {
        host.pump(&mut server);
        c.pump(&mut server);
    }
    let id = server.desktop().layout().focus().expect("it has the focus");
    let at = server.desktop().layout().resting(id).expect("a place");
    host.enter_pointer();
    host.motion(at.loc.x, at.loc.y);
    host.pump(&mut server);
    c.roundtrip(&mut server);
    let on = |e: &Seen| matches!(e, Seen::Pointed { surface, .. } if *surface == window.surface);
    assert!(c.seen.iter().any(on), "{:?}", c.seen);
    c.seen.clear();
    host.scroll_by_finger(10);
    host.pump(&mut server);
    c.roundtrip(&mut server);
    let by = Seen::Source(FINGER);
    let stopped = Seen::Stopped { horizontal: false };
    let scrolled = Seen::Axis {
        horizontal: false,
        value: 2560,
    };
    // Its frame callback is no part of it.
    c.seen
        .retain(|e| !matches!(e, Seen::Done(_) | Seen::Deleted(_)));
    assert_eq!(c.seen, [by.clone(), scrolled, by, stopped]);
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn accepts_the_time_a_device_gives_its_input() {
    let (mut server, mut c, _) = pointed();
    server.advance(ms(1000));
    c.timed.at.clear();
    for (at, event) in [
        (
            980,
            Event::Button {
                code: 0x110,
                pressed: true,
            },
        ),
        (
            985,
            Event::Button {
                code: 0x110,
                pressed: false,
            },
        ),
        (990, scroll(false, true)),
        (995, Event::AxisStop),
    ] {
        send(&mut server, Event::At(ms(at)));
        send(&mut server, event);
    }
    // Motion says when it was itself, and the place it led to is of then.
    let motion = Motion {
        time: 997_000,
        by: [256, 0],
        raw: [256, 0],
    };
    send(&mut server, Event::Relative(motion));
    send(&mut server, Event::Pointer { x: 5, y: 4 });
    c.roundtrip(&mut server);
    assert_eq!(c.timed.at, [980, 985, 990, 995, 997]);
}

#[test]
fn rejects_times_ahead_of_now_and_before_the_last() {
    let (mut server, mut c, _) = pointed();
    server.advance(ms(1000));
    c.timed.at.clear();
    let mut click = |at: Option<u64>, pressed| {
        if let Some(at) = at {
            send(&mut server, Event::At(ms(at)));
        }
        send(
            &mut server,
            Event::Button {
                code: 0x110,
                pressed,
            },
        );
        c.roundtrip(&mut server);
        c.timed.at.last().copied()
    };
    assert_eq!(click(Some(5000), true), Some(1000), "a clock ahead of ours");
    assert_eq!(click(Some(400), false), Some(1000), "back in time");
    // What no device says happened is of now.
    server.advance(ms(50));
    send(
        &mut server,
        Event::Button {
            code: 0x110,
            pressed: true,
        },
    );
    c.roundtrip(&mut server);
    assert_eq!(c.timed.at.last(), Some(&1050));
}
