use std::time::Duration;

use layout::{Action, Size};

use super::*;
use crate::backend::Event;
use crate::desktop::switcher::cards::Card;
use crate::desktop::{OWN, Options};
use crate::input::bindings::key;
use crate::server::Order;

const ALT: u32 = 0x08;
const BTN_LEFT: u32 = 0x110;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn desktop(demo: u32) -> Desktop {
    let mut desktop = Desktop::new(Options {
        demo,
        alt_is_mod: false,
    });
    let size = Size { w: 1600, h: 900 };
    desktop.handle(Event::Resized(size), ms(0));
    // The windows are where they stay.
    desktop.handle(Event::Frame, ms(900));
    desktop
}

fn hold(desktop: &mut Desktop, depressed: u32, now: Duration) {
    desktop.handle(Event::Modifiers(depressed), now);
    let state = Event::ModifierState {
        depressed,
        latched: 0,
        locked: 0,
        group: 0,
    };
    desktop.handle(state, now);
}

fn tap(desktop: &mut Desktop, code: u32, now: Duration) {
    for pressed in [true, false] {
        desktop.handle(Event::Key { code, pressed }, now);
    }
}

/// Alt+Tab held until the cards are there, at 1120 ms.
fn choosing(demo: u32) -> Desktop {
    let mut desktop = desktop(demo);
    hold(&mut desktop, ALT, ms(1000));
    tap(&mut desktop, key::TAB, ms(1000));
    wait(&mut desktop, ms(1120));
    desktop
}

fn wait(desktop: &mut Desktop, now: Duration) {
    desktop.set_time(now);
    desktop.timeout();
}

fn orders(desktop: &mut Desktop) -> Vec<Order> {
    let mut orders = Vec::new();
    desktop.take_orders(&mut orders);
    orders
}

fn elements(desktop: &mut Desktop) -> Vec<Element> {
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    scene.elements
}

/// How opaque the panel behind the cards is drawn, if it is.
fn panel(desktop: &mut Desktop) -> Option<f32> {
    let elements = elements(desktop);
    let found = elements.iter().find(|e| e.colour == PANEL);
    found.map(|e| e.opacity)
}

fn cards(desktop: &Desktop) -> Vec<WindowId> {
    desktop.shown.cards.shown.iter().map(|c| c.window).collect()
}

fn click(desktop: &mut Desktop, x: i32, y: i32, now: Duration) {
    desktop.handle(Event::Pointer { x, y }, now);
    for pressed in [true, false] {
        let code = BTN_LEFT;
        desktop.handle(Event::Button { code, pressed }, now);
    }
}

/// WCAG's contrast of the titles of the cards not chosen, on the panel over a
/// white window that nothing blurred.
fn titles_over_white(panel: f32) -> f32 {
    let ground = |i: u32| {
        let of = ((PANEL >> (16 - 8 * i)) & 0xff) as f32;
        of * panel + 255.0 * (1.0 - panel)
    };
    let text = |i: u32| ground(i) + (255.0 - ground(i)) * 170.0 / 255.0;
    let light = |c: &dyn Fn(u32) -> f32| {
        let linear = |v: f32| ((v / 255.0 + 0.055) / 1.055).powf(2.4);
        0.2126 * linear(c(0)) + 0.7152 * linear(c(1)) + 0.0722 * linear(c(2))
    };
    (light(&text) + 0.05) / (light(&ground) + 0.05)
}

#[test]
fn the_panel_is_thin_only_where_what_is_behind_it_is_blurred() {
    let mut desktop = choosing(2);
    assert!(desktop.blurs(), "the setting is on");
    let alone = panel(&mut desktop).expect("a panel");
    assert!(titles_over_white(alone) >= 4.5, "{alone}");
    desktop.renderer_blurs(true);
    assert!(panel(&mut desktop).expect("a panel") < alone);
}

#[test]
fn a_quick_tap_draws_nothing() {
    let mut desktop = desktop(3);
    hold(&mut desktop, ALT, ms(1000));
    tap(&mut desktop, key::TAB, ms(1000));
    assert_eq!(desktop.deadline(), Some(ms(1120)));
    wait(&mut desktop, ms(1119));
    assert_eq!(panel(&mut desktop), None);
    hold(&mut desktop, 0, ms(1119));
    assert_eq!(desktop.deadline(), None);
    wait(&mut desktop, ms(2000));
    assert_eq!(panel(&mut desktop), None);
}

#[test]
fn held_a_moment_every_window_has_a_card_until_alt_is_let_go() {
    let mut desktop = choosing(3);
    assert!(desktop.dirty());
    assert!(panel(&mut desktop).is_some());
    assert_eq!(cards(&desktop).len(), 3);
    assert_eq!(desktop.deadline(), None, "nothing more is waited for");
    assert!(!desktop.animating());
    hold(&mut desktop, 0, ms(1200));
    assert!(desktop.dirty());
    assert_eq!(panel(&mut desktop), None);
    assert!(cards(&desktop).is_empty());
}

#[test]
fn a_minimized_window_has_a_card_and_comes_back() {
    let mut desktop = desktop(3);
    let window = desktop.layout.focus().unwrap();
    desktop.apply(Action::Minimize(window));
    hold(&mut desktop, ALT, ms(1000));
    tap(&mut desktop, key::TAB, ms(1000));
    wait(&mut desktop, ms(1120));
    assert_eq!(cards(&desktop).len(), 3);
    assert_eq!(desktop.switcher.chosen(), Some(window));
    hold(&mut desktop, 0, ms(1200));
    assert_eq!(desktop.layout.focus(), Some(window));
    assert!(desktop.layout.placement(window).is_some());
}

#[test]
fn they_fade_in_and_then_ask_for_no_frame() {
    let mut desktop = desktop(3);
    desktop.animate = true;
    hold(&mut desktop, ALT, ms(5000));
    tap(&mut desktop, key::TAB, ms(5000));
    wait(&mut desktop, ms(5120));
    assert_eq!(panel(&mut desktop), Some(0.0));
    assert!(desktop.animating());
    desktop.handle(Event::Frame, ms(5170));
    let half = panel(&mut desktop).unwrap();
    assert!(half > 0.0);
    desktop.handle(Event::Frame, ms(5220));
    assert!(desktop.dirty(), "drawn once as they stay");
    assert!(panel(&mut desktop).unwrap() > half * 1.9);
    assert!(!desktop.animating());
    desktop.handle(Event::Frame, ms(5240));
    assert!(!desktop.dirty());
}

#[test]
fn esc_takes_them_away_and_the_next_step_waits_again() {
    let mut desktop = choosing(3);
    tap(&mut desktop, key::ESC, ms(1300));
    assert_eq!(panel(&mut desktop), None);
    assert_eq!(desktop.deadline(), None);
    tap(&mut desktop, key::TAB, ms(1400));
    assert_eq!(panel(&mut desktop), None);
    assert_eq!(desktop.deadline(), Some(ms(1520)));
}

#[test]
fn locking_takes_them_away() {
    let mut desktop = choosing(3);
    desktop.set_locked(true);
    assert!(!desktop.shown.on(OWN));
    desktop.set_locked(false);
    assert_eq!(panel(&mut desktop), None);
}

#[test]
fn a_closed_window_leaves_the_row() {
    let mut desktop = choosing(3);
    let gone = desktop.switcher.chosen().unwrap();
    tap(&mut desktop, key::Q, ms(1300));
    let left = cards(&desktop);
    assert_eq!(left.len(), 2);
    assert!(!left.contains(&gone));
    assert!(panel(&mut desktop).is_some());
}

#[test]
fn a_click_on_a_card_goes_to_its_window() {
    let mut desktop = choosing(3);
    let card = desktop.shown.cards.shown[2];
    let before = desktop.layout().focus();
    assert_ne!(Some(card.window), before);
    assert_ne!(Some(card.window), desktop.switcher.chosen());
    orders(&mut desktop);
    let (x, y) = (card.picture.loc.x + 5, card.picture.loc.y + 5);
    click(&mut desktop, x, y, ms(1300));
    assert_eq!(desktop.layout().focus(), Some(card.window));
    let there = desktop.layout().resting(card.window).unwrap();
    let to = desktop.pointer().unwrap();
    assert_eq!(
        to.x,
        there.loc.x + there.size.w / 2,
        "the pointer goes along"
    );
    assert_eq!(panel(&mut desktop), None);
    let button = |o: &Order| matches!(o, Order::Button { .. });
    assert!(!orders(&mut desktop).iter().any(button));
}

#[test]
fn a_click_beside_the_cards_goes_nowhere_and_to_no_client() {
    let mut desktop = choosing(3);
    let before = desktop.layout().focus();
    orders(&mut desktop);
    click(&mut desktop, 2, 2, ms(1300));
    assert_eq!(desktop.layout().focus(), before);
    assert!(panel(&mut desktop).is_some());
    let button = |o: &Order| matches!(o, Order::Button { .. });
    assert!(!orders(&mut desktop).iter().any(button));
}

#[test]
fn the_chosen_card_has_the_ring_around_its_picture() {
    let mut desktop = choosing(3);
    let chosen = desktop.switcher.chosen().unwrap();
    let card = |c: &&Card<WindowId>| c.window == chosen;
    let picture = desktop.shown.cards.shown.iter().find(card).unwrap().picture;
    let elements = elements(&mut desktop);
    let framed = |e: &&Element| match e.content {
        Content::Border(width) | Content::Gradient { width, .. } => width == RING,
        _ => false,
    };
    let ring = elements.iter().rfind(framed).unwrap();
    let r = ring.rect;
    // A picture's own shape may leave a pixel to its card's.
    assert!((r.loc.x + RING + APART - picture.loc.x).abs() <= 1, "{r:?}");
    assert!((r.right() - RING - APART - picture.right()).abs() <= 1);
}

#[test]
fn a_fullscreen_window_is_not_scanned_out_under_the_cards() {
    let mut desktop = desktop(2);
    hold(&mut desktop, 0x41, ms(950));
    tap(&mut desktop, key::F, ms(950));
    hold(&mut desktop, ALT, ms(1000));
    tap(&mut desktop, key::TAB, ms(1000));
    assert!(desktop.may_scan_out(OWN), "nothing is over it yet");
    wait(&mut desktop, ms(1120));
    assert!(!desktop.may_scan_out(OWN));
    tap(&mut desktop, key::ESC, ms(1200));
    assert!(desktop.may_scan_out(OWN));
}

#[test]
fn a_button_whose_release_never_comes_is_forgotten_with_the_pointer() {
    let mut desktop = choosing(3);
    desktop.handle(Event::Pointer { x: 5, y: 5 }, ms(1130));
    let code = BTN_LEFT;
    let pressed = true;
    desktop.handle(Event::Button { code, pressed }, ms(1130));
    assert_eq!(desktop.shown.taken, [code]);
    desktop.lose_pointer();
    assert!(
        !desktop.card_button(code, false),
        "a later one is no card's"
    );
}

#[test]
fn every_card_has_a_faint_edge_right_around_its_picture() {
    let mut desktop = choosing(3);
    wait(&mut desktop, ms(1300));
    desktop.handle(Event::Frame, ms(1300));
    let elements = elements(&mut desktop);
    let line = Content::Border(OVERVIEW_BACKDROP_LINE.0);
    let edges = elements
        .iter()
        .filter(|e| e.content == line && (e.colour, e.opacity) == OVERVIEW_BACKDROP_EDGE);
    let edges: Vec<Rect> = edges.map(|e| e.rect).collect();
    assert_eq!(edges.len(), 3);
    for edge in edges {
        let within = |e: &&Element| e.clip == Some(edge);
        assert!(elements.iter().any(|e| within(&e)), "{edge:?}");
    }
}
