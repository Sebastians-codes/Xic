use std::time::Duration;

use layout::Size;

use super::*;
use crate::backend::Event;
use crate::desktop::Options;
use crate::server::{ClientId, Wish};
use crate::shell::XdgId;

const FRAME: Duration = Duration::from_millis(16);

/// A desktop of `demo` windows, grown in and still, at one second.
fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    desktop.change(crate::desktop::settings::Change::Animations(true));
    desktop.handle(Event::Resized(Size { w: 1000, h: 600 }), Duration::ZERO);
    settle(&mut desktop, Duration::from_secs(1));
    desktop
}

fn settle(desktop: &mut Desktop, until: Duration) {
    let mut now = desktop.now;
    while desktop.animating() && now < until {
        now += FRAME;
        desktop.handle(Event::Frame, now);
        desktop.set_time(now);
        desktop.timeout();
    }
    desktop.set_time(until);
}

fn client(n: u32) -> WindowRef {
    WindowRef {
        client: ClientId::made(n),
        xdg: XdgId::made(n),
    }
}

fn orders(desktop: &mut Desktop) -> Vec<Order> {
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    orders
}

fn forgets(desktop: &mut Desktop) -> Vec<WindowRef> {
    let all = orders(desktop).into_iter();
    all.filter_map(|o| match o {
        Order::Forget(w) => Some(w),
        _ => None,
    })
    .collect()
}

fn map(desktop: &mut Desktop, window: WindowRef) {
    let now = desktop.now;
    desktop.wish(
        Wish::Mapped {
            window,
            fullscreen: false,
            settle: false,
            about: Default::default(),
        },
        now,
    );
}

#[test]
fn a_frame_of_a_motion_waits_for_clients_with_windows() {
    let mut desktop = desktop(0);
    map(&mut desktop, client(1));
    assert!(desktop.animating(), "growing in");
    let now = desktop.now + FRAME;
    desktop.handle(Event::Frame, now);
    assert!(desktop.frame_held());
    // Half a refresh at the 60 Hz it takes until told otherwise.
    let due = now + Duration::from_nanos(8_333_333);
    assert_eq!(desktop.deadline(), Some(due));
    desktop.set_time(due);
    desktop.timeout();
    assert!(!desktop.frame_held() && desktop.dirty());
}

#[test]
fn a_frame_of_a_motion_of_demo_windows_alone_is_not_held() {
    let mut desktop = desktop(1);
    let now = desktop.now;
    desktop.handle(Event::Modifiers(0x40), now);
    let press = Event::Key {
        code: crate::input::bindings::key::ENTER,
        pressed: true,
    };
    desktop.handle(press, now);
    assert!(desktop.animating());
    desktop.handle(Event::Frame, now + FRAME);
    assert!(!desktop.frame_held());
    assert_eq!(desktop.deadline(), None);
}

#[test]
fn a_held_frame_goes_when_it_is_composed() {
    let mut desktop = desktop(0);
    map(&mut desktop, client(1));
    desktop.handle(Event::Frame, desktop.now + FRAME);
    assert!(desktop.frame_held());
    desktop.compose(&mut crate::render::scene::Scene::default(), |_, _, _, _| {});
    assert!(!desktop.frame_held());
}

#[test]
fn a_closed_window_in_sight_is_forgotten_only_once_faded() {
    let mut desktop = desktop(0);
    map(&mut desktop, client(1));
    settle(&mut desktop, Duration::from_secs(2));
    orders(&mut desktop);
    let now = desktop.now;
    desktop.wish(Wish::Unmapped(client(1)), now);
    assert_eq!(forgets(&mut desktop), []);
    assert!(desktop.animating());
    settle(&mut desktop, Duration::from_secs(3));
    assert_eq!(forgets(&mut desktop), [client(1)]);
}

#[test]
fn a_closed_window_out_of_sight_is_forgotten_at_once() {
    let mut desktop = desktop(0);
    map(&mut desktop, client(1));
    settle(&mut desktop, Duration::from_secs(2));
    let now = desktop.now;
    desktop.handle(Event::Modifiers(0x40), now);
    let second = Event::Key {
        code: crate::input::bindings::key::DIGIT_1 + 1,
        pressed: true,
    };
    desktop.handle(second, now);
    settle(&mut desktop, Duration::from_secs(3));
    orders(&mut desktop);
    desktop.wish(Wish::Unmapped(client(1)), desktop.now);
    assert_eq!(forgets(&mut desktop), [client(1)]);
}

#[test]
fn turning_animations_off_lets_every_kept_window_go() {
    let mut desktop = desktop(0);
    map(&mut desktop, client(1));
    settle(&mut desktop, Duration::from_secs(2));
    desktop.wish(Wish::Unmapped(client(1)), desktop.now);
    orders(&mut desktop);
    desktop.change(crate::desktop::settings::Change::Animations(false));
    assert_eq!(forgets(&mut desktop), [client(1)]);
    assert!(!desktop.animating());
    map(&mut desktop, client(2));
    assert!(!desktop.animating(), "no growing in");
    assert!(desktop.settings().contains("animations off "));
}
