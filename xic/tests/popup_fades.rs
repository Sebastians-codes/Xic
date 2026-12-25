//! Popups growing out of where they were opened and going back into it: only
//! a picture of a closed one goes, and once it is gone nothing wakes the loop.

mod client;
mod menus;
mod panel;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window};
use menus::{Menu, On, close, map, popup};
use xic::config;
use xic::event_loop::{EventLoop, Input};
use xic::render::cpu::Pixels;
use xic::render::scene::{Content, Element};

const FRAME: Duration = Duration::from_millis(16);

/// A window with animations on, at rest.
fn setup() -> (EventLoop, TestClient, Shell, Window) {
    let mut server = panel::server();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    server.input(Input::Set {
        key: "animations".into(),
        value: "on".into(),
    });
    (server, c, s, window)
}

fn open(server: &mut EventLoop, c: &mut TestClient, s: Shell, window: Window) -> Menu {
    let menu = popup(c, s, On::Xdg(window.xdg));
    map(server, c, s, menu);
    menu
}

/// What draws the popup: the 20 square buffer.
fn drawn(server: &mut EventLoop) -> Option<Element> {
    server.with_pixels(|scene, pixels| {
        let popup = |e: &&Element| match e.content {
            Content::Surface(shown) => pixels.image(shown.key).is_some_and(|i| i.width == 20),
            _ => false,
        };
        scene.elements.iter().find(popup).copied()
    })
}

fn frames(server: &mut EventLoop, c: &mut TestClient, count: u32) {
    for _ in 0..count {
        server.advance(FRAME);
        server.frame();
    }
    c.pump(server);
}

/// Frames until nothing moves; how strongly the popup was drawn at each.
fn settle(server: &mut EventLoop, c: &mut TestClient) -> Vec<f32> {
    let mut seen = Vec::new();
    for _ in 0..100 {
        if !server.desktop().animating() {
            break;
        }
        frames(server, c, 1);
        seen.push(drawn(server).map_or(0.0, |e| e.opacity));
    }
    assert!(!server.desktop().animating());
    seen
}

#[test]
fn a_popup_grows_and_is_then_drawn_as_it_is() {
    let (mut server, mut c, s, window) = setup();
    open(&mut server, &mut c, s, window);
    assert!(server.desktop().animating());
    frames(&mut server, &mut c, 1);
    let coming = drawn(&mut server).expect("it is on its way");
    assert!(coming.opacity > 0.0 && coming.opacity < 1.0, "{coming:?}");
    let seen = settle(&mut server, &mut c);
    assert!(seen.is_sorted(), "{seen:?}");
    let there = drawn(&mut server).unwrap();
    assert_eq!((there.opacity, there.smooth), (1.0, false));
    assert_eq!((there.rect.size.w, there.rect.size.h), (20, 20));
    // It took its part of what windows take.
    let took = FRAME * seen.len() as u32;
    let whole = Duration::from_millis(config::FADE_MS).mul_f32(config::POPUP_FADE);
    assert!(took <= whole + 2 * FRAME, "{took:?}");
}

#[test]
fn a_closed_popup_goes_as_a_picture_that_takes_no_input() {
    let (mut server, mut c, s, window) = setup();
    let menu = open(&mut server, &mut c, s, window);
    settle(&mut server, &mut c);
    let there = drawn(&mut server).unwrap().rect;
    close(&mut c, menu);
    c.roundtrip(&mut server);
    assert_eq!(server.server().remains().len(), 1);
    c.seen.clear();
    panel::point(&mut server, there.loc.x + 5, there.loc.y + 5);
    c.roundtrip(&mut server);
    let on_popup =
        |e: &Seen| matches!(e, Seen::Pointed { surface, .. } if *surface == menu.surface);
    assert!(!c.seen.iter().any(on_popup), "{:?}", c.seen);
    frames(&mut server, &mut c, 1);
    assert!(drawn(&mut server).is_some_and(|e| e.opacity < 1.0));
    let seen = settle(&mut server, &mut c);
    assert!(seen.is_sorted_by(|a, b| a >= b), "{seen:?}");
    assert!(drawn(&mut server).is_none());
    assert!(server.server().remains().is_empty());
    assert_eq!(c.error(), None);
}

#[test]
fn one_closed_while_it_comes_goes_from_as_far_as_it_got() {
    let (mut server, mut c, s, window) = setup();
    let menu = open(&mut server, &mut c, s, window);
    frames(&mut server, &mut c, 2);
    let got = drawn(&mut server).unwrap().opacity;
    close(&mut c, menu);
    c.roundtrip(&mut server);
    let seen = settle(&mut server, &mut c);
    assert!(seen.iter().all(|&o| o <= got), "{got} {seen:?}");
}

#[test]
fn the_same_surface_shown_again_is_drawn_from_its_new_buffer() {
    let (mut server, mut c, s, window) = setup();
    let menu = open(&mut server, &mut c, s, window);
    settle(&mut server, &mut c);
    c.attach(menu.surface, None);
    c.commit(menu.surface);
    c.roundtrip(&mut server);
    assert_eq!(server.server().remains().len(), 1);
    map(&mut server, &mut c, s, menu);
    assert!(server.server().remains().is_empty());
    settle(&mut server, &mut c);
    assert!(drawn(&mut server).is_some_and(|e| e.opacity == 1.0));
    assert_eq!(c.error(), None);
}

#[test]
fn with_animations_off_popups_come_and_go_at_once() {
    let (mut server, mut c, s, window) = setup();
    server.input(Input::Set {
        key: "animations".into(),
        value: "off".into(),
    });
    let menu = open(&mut server, &mut c, s, window);
    assert!(!server.desktop().animating());
    assert!(drawn(&mut server).is_some_and(|e| e.opacity == 1.0));
    close(&mut c, menu);
    c.roundtrip(&mut server);
    assert!(drawn(&mut server).is_none());
    assert!(server.server().remains().is_empty());
}

#[test]
fn of_a_client_that_left_no_popup_is_kept() {
    let (mut server, mut c, s, window) = setup();
    let menu = open(&mut server, &mut c, s, window);
    close(&mut c, menu);
    c.roundtrip(&mut server);
    drop(c);
    let mut other = TestClient::connect(&mut server);
    other.roundtrip(&mut server);
    // Its window alone.
    assert_eq!(server.server().remains().len(), 1);
    settle(&mut server, &mut other);
    assert!(server.server().remains().is_empty());
}
