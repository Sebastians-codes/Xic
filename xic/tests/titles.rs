//! The icons and titles of Alt+Tab's cards: xic tells its shell where they
//! go, and shows over the cards what the shell draws there.

mod client;
mod panel;

use std::os::unix::fs::FileExt;
use std::time::Duration;

use client::{Seen, TestClient};
use layout::{MonitorId, Point, Rect, Size};
use wire::proto::xdg_toplevel;
use wire::proto::xic_shell_v1::{error, req};
use wire::proto::zwlr_layer_shell_v1::layer;
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::rules::{Rule, Set};

use panel::*;

const TAB: u32 = 15;
const ALT: u32 = 56;
const MOD1: u32 = 0x08;

fn alt(server: &mut EventLoop, down: bool) {
    let mods = if down { MOD1 } else { 0 };
    for event in [
        Event::Key {
            code: ALT,
            pressed: down,
        },
        Event::Modifiers(mods),
        Event::ModifierState {
            depressed: mods,
            latched: 0,
            locked: 0,
            group: 0,
        },
    ] {
        server.input(Input::Backend(event));
    }
}

fn tap(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
}

/// Alt held after a Tab, until the cards have come in.
fn cards(server: &mut EventLoop) {
    alt(server, true);
    tap(server, TAB);
    for _ in 0..3 {
        server.advance(Duration::from_millis(120));
        server.input(Input::Due);
        server.input(Input::Backend(Event::Frame));
    }
}

/// Two windows, and a shell that spoke `version` of the protocol.
fn choosing(version: u32) -> (EventLoop, Vec<App>, Panel, u32) {
    let mut server = server();
    let apps = vec![app(&mut server), app(&mut server)];
    let mut p = panel(&mut server);
    let (global, _) = p.c.global("xic_shell_v1").unwrap();
    let id = p.c.bind(global, "xic_shell_v1", version);
    p.c.roundtrip(&mut server);
    p.c.seen.clear();
    (server, apps, p, id)
}

type Card = (u32, (i32, i32, i32, i32));

/// What the shell heard of the cards, each time: where, the chosen, and all.
fn heard(server: &mut EventLoop, c: &mut TestClient) -> Vec<(String, u32, Vec<Card>)> {
    c.roundtrip(server);
    let mut told: Vec<(String, u32, Vec<Card>)> = Vec::new();
    for seen in c.seen.drain(..) {
        match seen {
            Seen::Cards { output, chosen } => told.push((output, chosen, Vec::new())),
            Seen::Card { window, at } => told.last_mut().unwrap().2.push((window, at)),
            _ => {}
        }
    }
    told
}

#[test]
fn the_shell_hears_where_the_titles_go_until_the_cards_go() {
    let (mut server, _apps, mut p, _) = choosing(6);
    cards(&mut server);
    let told = heard(&mut server, &mut p.c);
    let [(output, chosen, titles)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!((output.as_str(), *chosen), ("nested", 1));
    let windows: Vec<u32> = titles.iter().map(|t| t.0).collect();
    assert_eq!(windows, [2, 1], "the one in use first");
    for (_, (x, y, w, h)) in titles {
        assert!(
            *x > 0 && *y > SCREEN.1 / 2 && *w > 0 && *h > 0,
            "{titles:?}"
        );
        assert!(x + w < SCREEN.0 && y + h < SCREEN.1);
    }
    tap(&mut server, TAB);
    let told = heard(&mut server, &mut p.c);
    assert_eq!(told, [("nested".into(), 2, titles.clone())]);
    alt(&mut server, false);
    assert_eq!(
        heard(&mut server, &mut p.c),
        [(String::new(), 0, Vec::new())]
    );
}

#[test]
fn a_quick_tap_tells_the_shell_of_no_cards() {
    let (mut server, _apps, mut p, _) = choosing(6);
    alt(&mut server, true);
    tap(&mut server, TAB);
    alt(&mut server, false);
    server.advance(Duration::from_millis(300));
    server.input(Input::Due);
    assert_eq!(heard(&mut server, &mut p.c), []);
}

#[test]
fn a_shell_of_the_fifth_version_hears_nothing_of_cards() {
    let (mut server, _apps, mut p, _) = choosing(5);
    cards(&mut server);
    assert_eq!(heard(&mut server, &mut p.c), []);
    alt(&mut server, false);
    assert_eq!(heard(&mut server, &mut p.c), []);
}

/// A yellow surface over the whole monitor, on the overlay layer.
fn over(server: &mut EventLoop, p: &mut Panel, titles_of: Option<u32>) -> u32 {
    let mut a = ask(layer::OVERLAY, ALL, (0, 0), YELLOW);
    a.zone = -1;
    let up = p.asked(server, a);
    if let Some(id) = titles_of {
        p.c.send(|out| req::titles_surface(out, id, up.surface));
    }
    p.show(server, up, YELLOW);
    up.surface
}

#[test]
fn the_titles_show_over_the_cards_and_never_without_them() {
    let (mut server, _apps, mut p, id) = choosing(6);
    over(&mut server, &mut p, Some(id));
    assert_ne!(pixel(&mut server, 200, 150), YELLOW, "no cards yet");
    cards(&mut server);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW);
    tap(&mut server, key::ESC);
    assert_ne!(pixel(&mut server, 200, 150), YELLOW);
}

#[test]
fn the_cards_lie_over_the_shells_other_layers() {
    let (mut server, _apps, mut p, _) = choosing(6);
    over(&mut server, &mut p, None);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW);
    cards(&mut server);
    assert_ne!(pixel(&mut server, 200, 150), YELLOW);
}

#[test]
fn the_titles_never_take_the_pointer() {
    let (mut server, mut apps, mut p, id) = choosing(6);
    over(&mut server, &mut p, Some(id));
    p.c.seen.clear();
    apps[1].c.seen.clear();
    let at = window_at(&server);
    click(&mut server, at.loc.x + 1, at.loc.y + 1);
    cards(&mut server);
    point(&mut server, 200, 150);
    p.c.roundtrip(&mut server);
    apps[1].c.roundtrip(&mut server);
    let on = |e: &Seen| matches!(e, Seen::Pointed { .. });
    assert!(!p.c.seen.iter().any(on), "{:?}", p.c.seen);
    assert!(apps[1].c.seen.iter().any(on), "{:?}", apps[1].c.seen);
}

#[test]
fn a_surface_that_is_no_layer_cannot_hold_the_titles() {
    let (mut server, _apps, mut p, id) = choosing(6);
    let surface = p.c.surface(p.s.graphics);
    p.c.send(|out| req::titles_surface(out, id, surface));
    p.c.pump(&mut server);
    assert_eq!(p.c.error(), Some((id, error::NOT_A_LAYER)));
}

const RULES: &[Rule] = &[Rule {
    app_id: Some("secret"),
    set: Set {
        hidden_from_shares: Some(true),
        ..Set::NONE
    },
    ..Rule::ANY
}];

/// A window of an app hidden from shares.
fn secret(server: &mut EventLoop) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let keyboard = c.keyboard(s);
    let window = c.unmapped(s);
    c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, "secret"));
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    App {
        c,
        s,
        window,
        keyboard,
    }
}

/// What a share of the screen has at (200, 150).
fn shared(server: &mut EventLoop, viewer: &mut Panel) -> u32 {
    shared_at(server, viewer, (200, 150))
}

fn shared_at(server: &mut EventLoop, viewer: &mut Panel, (x, y): (i32, i32)) -> u32 {
    let c = &mut viewer.c;
    let capture = c.capture_globals();
    c.roundtrip(server);
    let session = c.capture_session(capture, 0);
    c.heard(server, session);
    let (buffer, file) = c.picture(viewer.s.graphics, SCREEN, 0x00ab_cdef);
    let frame = c.capture_frame(session);
    c.attach_capture(frame, buffer);
    c.take(frame);
    c.heard(server, frame);
    let mut pixel = [0; 4];
    let at = (y * SCREEN.0 + x) as u64 * 4;
    file.read_exact_at(&mut pixel, at).unwrap();
    u32::from_ne_bytes(pixel) & 0x00ff_ffff
}

#[test]
fn a_share_has_the_titles_of_windows_it_may_show() {
    let (mut server, _apps, mut p, id) = choosing(6);
    over(&mut server, &mut p, Some(id));
    cards(&mut server);
    let mut viewer = panel(&mut server);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_share_has_no_titles_once_a_hidden_window_is_among_the_cards() {
    let (mut server, _apps, mut p, id) = choosing(6);
    server.use_rules(RULES);
    let mut hidden = secret(&mut server);
    let surface = over(&mut server, &mut p, Some(id));
    cards(&mut server);
    let mut viewer = panel(&mut server);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "the monitor has them");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    // It closes, and the shell has yet to draw the titles without its own.
    hidden.c.attach(hidden.window.surface, None);
    hidden.c.commit(hidden.window.surface);
    hidden.c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "still the old ones");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
    // The next cards are without it.
    alt(&mut server, false);
    cards(&mut server);
    assert_ne!(
        shared(&mut server, &mut viewer),
        YELLOW,
        "still the old ones"
    );
    p.c.commit(surface);
    p.c.roundtrip(&mut server);
    assert_eq!(shared(&mut server, &mut viewer), YELLOW);
}

#[test]
fn a_share_has_no_titles_of_an_overview_with_a_hidden_window() {
    let (mut server, _apps, mut p, id) = choosing(7);
    server.use_rules(RULES);
    let _hidden = secret(&mut server);
    over(&mut server, &mut p, Some(id));
    let mut viewer = panel(&mut server);
    keys(&mut server, LOGO, TAB);
    // Until it is at rest.
    server.advance(Duration::from_secs(2));
    server.input(Input::Backend(Event::Frame));
    assert_eq!(pixel(&mut server, 200, 150), YELLOW, "the monitor has them");
    assert_ne!(shared(&mut server, &mut viewer), YELLOW);
}

/// A second monitor like the first, `y` lower and to its right.
fn beside(server: &mut EventLoop, y: i32) {
    let (make, model, serial) = config::ASUS;
    let (w, h) = SCREEN;
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w, h },
        origin: Point { x: w, y },
        scale: 120,
        refresh: 60_000,
    });
}

#[test]
fn on_a_second_monitor_the_cards_and_their_titles_are_where_the_first_has_them() {
    let (mut server, mut apps, mut p, id) = choosing(6);
    beside(&mut server, 40);
    // On the second monitor: a window of its own, and the titles' surface.
    point(&mut server, SCREEN.0 + 200, 190);
    apps.push(app(&mut server));
    p.c.seen.clear();
    cards(&mut server);
    let (output, chosen, titles) = heard(&mut server, &mut p.c).remove(0);
    assert_eq!((output.as_str(), chosen, titles.len()), ("HDMI-A-1", 2, 3));
    let inside = |&(_, (x, y, w, h)): &Card| x > 0 && y > 0 && x + w < 400 && y + h < 300;
    assert!(titles.iter().all(inside), "{titles:?}");

    // Each window's picture is right over its title.
    let pictures: Vec<Rect> = server.with_pixels_of(1, |scene, _| {
        let clips = scene.elements.iter().filter_map(|e| e.clip);
        clips.filter(|c| c.right() <= SCREEN.0).collect()
    });
    for &(_, (x, y, w, _)) in &titles {
        let over = |p: &Rect| {
            let middle = p.loc.x + p.size.w / 2 - (x + w / 2);
            middle.abs() <= 1 && (0..20).contains(&(y - p.bottom()))
        };
        assert!(pictures.iter().any(over), "{titles:?}: {pictures:?}");
    }
    tap(&mut server, key::ESC);
    alt(&mut server, false);

    // The titles' surface is all over it, and nowhere on the first.
    over(&mut server, &mut p, Some(id));
    p.c.seen.clear();
    cards(&mut server);
    let (_, _, titles) = heard(&mut server, &mut p.c).remove(0);
    let (size, pixels) = server.picture_of(1);
    let yellow = |p: &u32| p & 0x00ff_ffff == YELLOW;
    assert_eq!((size.w, size.h), SCREEN);
    // All but the pointer, which is in the middle.
    let corners = [0, size.w - 1, size.w * (size.h - 1), size.w * size.h - 1];
    assert!(corners.iter().all(|&at| yellow(&pixels[at as usize])));
    assert!(!server.picture().1.iter().any(yellow));

    // A click a little above a title is on its card: to that window it goes.
    let (window, (x, y, w, _)) = titles[2];
    click(&mut server, SCREEN.0 + x + w / 2, 40 + y - 20);
    alt(&mut server, false);
    p.c.seen.clear();
    cards(&mut server);
    let (_, _, titles) = heard(&mut server, &mut p.c).pop().unwrap();
    assert_eq!(titles[0].0, window, "in use now");
}

const LOGO: u32 = 0x40;

#[test]
fn the_shell_hears_where_the_titles_of_a_resting_overview_go() {
    let (mut server, _apps, mut p, _) = choosing(7);
    keys(&mut server, LOGO, TAB);
    let told = heard(&mut server, &mut p.c);
    let [(output, chosen, titles)] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!((output.as_str(), *chosen), ("nested", 2));
    let mut windows: Vec<u32> = titles.iter().map(|t| t.0).collect();
    windows.sort_unstable();
    assert_eq!(windows, [1, 2]);
    for (_, (x, y, w, h)) in titles {
        assert!(*x >= 0 && *y >= 0 && x + w <= SCREEN.0 && y + h <= SCREEN.1);
        assert!(*w >= 60 && *h > 0, "{titles:?}");
    }
    keys(&mut server, 0, key::ESC);
    let gone = (String::new(), 0, Vec::new());
    assert_eq!(heard(&mut server, &mut p.c), [gone]);
}

/// Its titles surface holds one row, so it would draw these wrongly.
#[test]
fn a_shell_of_the_sixth_version_hears_nothing_of_the_overviews_titles() {
    let (mut server, _apps, mut p, _) = choosing(6);
    keys(&mut server, LOGO, TAB);
    let told = heard(&mut server, &mut p.c);
    assert!(told.iter().all(|t| t.2.is_empty()), "{told:?}");
}

#[test]
fn the_titles_show_over_a_resting_overview_and_go_with_it() {
    let (mut server, _apps, mut p, id) = choosing(7);
    over(&mut server, &mut p, Some(id));
    assert_ne!(pixel(&mut server, 200, 150), YELLOW);
    keys(&mut server, LOGO, TAB);
    assert!(server.desktop().layout().overview_open());
    assert_eq!(pixel(&mut server, 200, 150), YELLOW);
    keys(&mut server, 0, key::ESC);
    assert_ne!(pixel(&mut server, 200, 150), YELLOW);
}

const P: u32 = 25;
const F: u32 = 33;
const DIGIT_2: u32 = 3;

/// The focused window pinned, the other workspace shown, and where the
/// preview's picture and title are.
fn pinned(server: &mut EventLoop) -> [(i32, i32); 2] {
    // Wide enough a window for its preview to have room for a title.
    keys(server, LOGO, F);
    server.advance(Duration::from_secs(2));
    keys(server, LOGO, P);
    keys(server, LOGO, DIGIT_2);
    server.advance(Duration::from_secs(2));
    server.input(Input::Backend(Event::Frame));
    let (_, at) = server.desktop().pin_rect().expect("a preview");
    let middle = at.loc.x + at.size.w / 2;
    [
        (middle, at.loc.y + at.size.h / 3),
        (middle, at.bottom() - 9),
    ]
}

#[test]
fn a_pinned_preview_has_a_title_that_the_shell_draws() {
    let (mut server, _apps, mut p, id) = choosing(7);
    over(&mut server, &mut p, Some(id));
    let [_, title] = pinned(&mut server);
    let told = heard(&mut server, &mut p.c);
    let (output, _, titles) = told.last().expect("told");
    assert_eq!(
        (output.as_str(), titles.len(), titles[0].0),
        ("nested", 1, 2)
    );
    assert_eq!(pixel(&mut server, title.0, title.1), YELLOW);
    let mut viewer = panel(&mut server);
    assert_eq!(shared_at(&mut server, &mut viewer, title), YELLOW);
}

#[test]
fn a_share_has_neither_picture_nor_title_of_a_hidden_window_pinned() {
    let (mut server, _apps, mut p, id) = choosing(7);
    server.use_rules(RULES);
    let _hidden = secret(&mut server);
    over(&mut server, &mut p, Some(id));
    let [picture, title] = pinned(&mut server);
    assert_eq!(
        pixel(&mut server, title.0, title.1),
        YELLOW,
        "the monitor has it"
    );
    assert_ne!(pixel(&mut server, picture.0, picture.1), 0);
    let mut viewer = panel(&mut server);
    assert_eq!(shared_at(&mut server, &mut viewer, picture), 0);
    assert_ne!(shared_at(&mut server, &mut viewer, title), YELLOW);
}

/// The titles of cards that have gone, which the shell has yet to take away,
/// lie elsewhere than the preview's and are not drawn with it.
#[test]
fn a_pinned_preview_shows_only_its_own_strip_of_the_titles() {
    let (mut server, _apps, mut p, id) = choosing(7);
    let up = p.asked(&mut server, ask(layer::OVERLAY, CORNER, (40, 40), YELLOW));
    p.c.send(|out| req::titles_surface(out, id, up.surface));
    p.show(&mut server, up, YELLOW);
    pinned(&mut server);
    assert_ne!(pixel(&mut server, 20, 20), YELLOW);
}
