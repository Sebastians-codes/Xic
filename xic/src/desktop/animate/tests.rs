use std::time::Duration;

use layout::{MonitorId, Point, Size};

use super::*;
use crate::backend::Event;
use crate::desktop::{OWN, Options, Plug};
use crate::render::cpu;
use crate::render::scene::{Content, Element, Scene};
use crate::server::{ClientId, Wish};
use crate::shell::XdgId;
use layout::{Action, Horizontal};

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
fn a_frame_is_held_by_the_rate_of_its_own_monitor_with_number_0_empty() {
    let mut desktop = desktop(0);
    let plug = |number, connector: &str, x, refresh| Plug {
        number,
        connector: connector.to_owned(),
        id: MonitorId::new("make", "model", connector),
        window: Size { w: 1000, h: 600 },
        origin: Point { x, y: 0 },
        scale: crate::render::scale::ONE,
        refresh,
    };
    assert!(desktop.plug(&plug(OWN, "DP-1", 0, 60_000)));
    assert!(desktop.plug(&plug(2, "DP-2", 1000, 144_000)));
    desktop.unplug(OWN);
    map(&mut desktop, client(1));
    assert!(desktop.animating(), "growing in");
    let now = desktop.now + FRAME;
    desktop.handle_on(2, Event::Frame, now);
    // Half a refresh of the 144 Hz one.
    let due = now + Duration::from_nanos(3_472_222);
    assert_eq!(desktop.deadline(), Some(due));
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

fn looks(desktop: &mut Desktop, look: &[(&str, &str)]) {
    for (key, value) in look {
        desktop.change(crate::desktop::settings::read(key, value).unwrap());
    }
    // Gaps move the windows.
    let until = desktop.now + Duration::from_secs(1);
    settle(desktop, until);
}

fn picture(desktop: &mut Desktop) -> Scene {
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    scene
}

const BOTH: [(&str, &str); 4] = [
    ("gaps", "8"),
    ("corner-radius", "20"),
    ("shadow", "on"),
    ("focus-ring-end", "c4a7e7"),
];

#[test]
fn the_focus_moving_wakes_nothing_where_neither_ring_nor_shadow_is_drawn() {
    let mut desktop = desktop(2);
    let off = [("focus-ring-width", "0"), ("client-ring-width", "0")];
    looks(&mut desktop, &off);
    desktop.apply(Action::FocusColumn(Horizontal::Left));
    assert!(!desktop.animating());
}

#[test]
fn the_focus_moving_between_fullscreen_windows_wakes_nothing() {
    let mut desktop = desktop(2);
    looks(&mut desktop, &BOTH);
    for direction in [Horizontal::Left, Horizontal::Right] {
        desktop.apply(Action::ToggleFullscreen);
        desktop.apply(Action::FocusColumn(direction));
    }
    let now = desktop.now + Duration::from_secs(5);
    desktop.handle(Event::Frame, now);
    settle(&mut desktop, now + Duration::from_secs(5));
    desktop.apply(Action::FocusColumn(Horizontal::Left));
    let glides = |d: &Desktop| d.fades.active();
    assert!(!glides(&desktop));
}

#[test]
fn a_closing_window_s_shadow_lies_under_every_window_and_keeps_its_strength() {
    let mut desktop = desktop(2);
    looks(&mut desktop, &BOTH);
    let closing = desktop.layout.focus().unwrap();
    desktop.fade_out(closing, None);
    desktop.apply(Action::CloseWindow(closing));
    let scene = picture(&mut desktop);
    let shadow = |e: &Element| matches!(e.content, Content::Shadow { .. });
    let first_window = scene
        .elements
        .iter()
        .position(|e| matches!(e.content, Content::Number(_)) && e.corner_radius > 0);
    let shadows: Vec<_> = (0..scene.elements.len())
        .filter(|&i| shadow(&scene.elements[i]))
        .collect();
    assert_eq!(shadows.len(), 2, "{:?}", scene.elements);
    assert!(shadows.iter().all(|&i| Some(i) < first_window));
    // The focused one's was at full strength and has not begun to fade.
    let strongest = shadows.iter().map(|&i| scene.elements[i].opacity);
    assert_eq!(
        strongest.fold(0.0, f32::max),
        crate::config::SHADOW_STRENGTH
    );
}

#[test]
fn a_step_of_the_focus_fade_damages_no_window_s_middle() {
    let mut desktop = desktop(2);
    looks(&mut desktop, &BOTH);
    let now = desktop.now;
    let mut before = picture(&mut desktop);
    desktop.apply(Action::FocusColumn(Horizontal::Left));
    let middles: Vec<_> = before
        .elements
        .iter()
        .filter(|e| matches!(e.content, Content::Number(_)) && e.corner_radius > 0)
        .map(|e| {
            (
                e.rect.loc.x + e.rect.size.w / 2,
                e.rect.loc.y + e.rect.size.h / 2,
            )
        })
        .collect();
    assert_eq!(middles.len(), 2);
    // Its first step, one in between and the one it ends with.
    for at in [1, 16, 60, 70, 200] {
        desktop.handle(Event::Frame, now + Duration::from_millis(at));
        let after = picture(&mut desktop);
        let mut damage = Vec::new();
        cpu::damage(Some(&before), &after, &mut damage);
        for &(x, y) in &middles {
            let hit = damage
                .iter()
                .any(|r| x >= r.loc.x && x < r.right() && y >= r.loc.y && y < r.bottom());
            assert!(!hit, "at {at}: {damage:?}");
        }
        before = after;
    }
}
