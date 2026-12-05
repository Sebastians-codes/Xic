//! Layer surfaces: bars, wallpapers, launchers and notifications, of the
//! programs xic starts.

mod client;
mod panel;

use client::{Seen, TestClient};

use wire::proto::zwlr_layer_shell_v1::{error as shell_error, layer};
use wire::proto::zwlr_layer_surface_v1::{anchor, error};

use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

use panel::*;

#[test]
fn only_a_program_xic_started_is_offered_layers() {
    let mut server = server();
    assert!(panel(&mut server).c.global("zwlr_layer_shell_v1").is_some());
    let a = app(&mut server);
    assert!(a.c.global("zwlr_layer_shell_v1").is_none());
}

#[test]
fn a_bar_takes_its_zone_from_the_windows_and_gives_it_back() {
    let mut server = server();
    let mut a = app(&mut server);
    for _ in 0..3 {
        a.c.open_window(&mut server, a.s);
    }
    let before = window_at(&server);
    let mut p = panel(&mut server);
    let up = p.asked(&mut server, bar(30));
    assert_eq!(p.c.cover(up.layered).1, (SCREEN.0, 30));
    assert_eq!(window_at(&server), before, "nothing shown yet");
    p.show(&mut server, up, WHITE);
    let under = window_at(&server);
    assert_eq!(under.loc.y, before.loc.y + 30);
    assert_eq!(under.size.h, before.size.h - 30);
    server.advance(std::time::Duration::from_secs(2));
    server.input(Input::Frame);
    server.desktop().layout().check().unwrap();
    assert!(window_at(&server).loc.x >= 0 && window_at(&server).right() <= SCREEN.0);
    p.unmap(&mut server, up);
    assert_eq!(window_at(&server).size, before.size);
}

#[test]
fn an_unmapped_layer_surface_starts_over() {
    let mut server = server();
    let mut p = panel(&mut server);
    let up = p.map(&mut server, bar(30));
    p.unmap(&mut server, up);
    p.c.seen.clear();
    // As new: ask, be configured, show.
    p.c.anchor(up.layered, BAR, (0, 20));
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    assert_eq!(p.show(&mut server, up, WHITE), (SCREEN.0, 20));
    assert_eq!(pixel(&mut server, 200, 10), WHITE);
}

/// A wallpaper, something on the bottom layer, a window, a bar and a
/// notification, overlapping at the top left.
fn stacked() -> (EventLoop, App, Panel) {
    let mut server = server();
    let a = app(&mut server);
    let mut p = panel(&mut server);
    let mut wallpaper = ask(layer::BACKGROUND, ALL, (0, 0), BLUE);
    wallpaper.zone = -1;
    let mut over = |layer, side, colour| {
        let mut a = ask(layer, CORNER, (side, side), colour);
        a.zone = -1;
        p.map(&mut server, a)
    };
    over(layer::OVERLAY, 8, YELLOW);
    over(layer::TOP, 30, WHITE);
    over(layer::BOTTOM, 100, GREEN);
    p.map(&mut server, wallpaper);
    // The window grown in.
    while server.desktop().animating() {
        server.advance(std::time::Duration::from_millis(16));
        server.frame();
    }
    (server, a, p)
}

#[test]
fn layers_are_drawn_around_the_windows() {
    let (mut server, _a, _p) = stacked();
    assert_eq!(pixel(&mut server, 2, 2), YELLOW);
    assert_eq!(pixel(&mut server, 20, 20), WHITE);
    // Where the window's buffer does not reach, what is behind it shows.
    assert_eq!(pixel(&mut server, 50, 50), GREEN);
    assert_eq!(pixel(&mut server, 1, 50), GREEN, "beside the window");
    assert_eq!(pixel(&mut server, 1, 200), BLUE);
}

#[test]
fn a_fullscreen_window_covers_the_top_layer_and_not_the_overlay() {
    let (mut server, _a, mut p) = stacked();
    keys(&mut server, LOGO_SHIFT, key::F);
    server.advance(std::time::Duration::from_secs(2));
    server.input(Input::Frame);
    assert_eq!(pixel(&mut server, 20, 20), 0, "the window is over the bar");
    assert_eq!(pixel(&mut server, 2, 2), YELLOW);
    p.c.seen.clear();
    point(&mut server, 20, 20);
    p.c.roundtrip(&mut server);
    assert!(!p.c.seen.iter().any(|s| matches!(s, Seen::Pointed { .. })));
    point(&mut server, 2, 2);
    p.c.roundtrip(&mut server);
    assert!(p.c.seen.iter().any(|s| matches!(s, Seen::Pointed { .. })));
    keys(&mut server, LOGO_SHIFT, key::F);
    server.advance(std::time::Duration::from_secs(2));
    server.input(Input::Frame);
    assert_eq!(pixel(&mut server, 20, 20), WHITE);
}

fn entered(p: &Panel, up: Up) -> bool {
    p.c.seen.contains(&Seen::Entered {
        keyboard: p.keyboard,
        surface: up.surface,
    })
}

fn typed(c: &mut TestClient, server: &mut EventLoop) -> bool {
    c.seen.clear();
    keys(server, 0, 30);
    c.roundtrip(server);
    c.seen.iter().any(|s| matches!(s, Seen::Key { .. }))
}

#[test]
fn a_surface_that_keeps_the_keyboard_above_the_windows_has_it_while_shown() {
    for layer in [layer::TOP, layer::OVERLAY] {
        let mut server = server();
        let mut a = app(&mut server);
        let mut p = panel(&mut server);
        let mut wanted = ask(layer, CORNER, (50, 50), WHITE);
        wanted.keyboard = 1;
        let up = p.map(&mut server, wanted);
        assert!(entered(&p, up), "{:?}", p.c.seen);
        a.c.roundtrip(&mut server);
        let left = Seen::Left {
            keyboard: a.keyboard,
            surface: a.window.surface,
        };
        assert!(a.c.seen.contains(&left), "{:?}", a.c.seen);
        assert!(typed(&mut p.c, &mut server));
        // A click on the window does not take it.
        click(&mut server, 200, 150);
        assert!(!typed(&mut a.c, &mut server));
        a.c.seen.clear();
        p.unmap(&mut server, up);
        a.c.roundtrip(&mut server);
        assert!(typed(&mut a.c, &mut server));
    }
}

#[test]
fn other_surfaces_get_the_keyboard_only_by_a_click_if_they_take_keys_at_all() {
    for (layer, keyboard, takes) in [
        (layer::TOP, 0, false),
        (layer::TOP, 2, true),
        (layer::BOTTOM, 1, true),
    ] {
        let mut server = server();
        let mut a = app(&mut server);
        let mut p = panel(&mut server);
        let mut wanted = ask(layer, anchor::BOTTOM | anchor::LEFT, (50, 50), WHITE);
        (wanted.keyboard, wanted.zone) = (keyboard, 50);
        p.map(&mut server, wanted);
        assert!(typed(&mut a.c, &mut server), "not before a click");
        click(&mut server, 10, SCREEN.1 - 10);
        assert_eq!(typed(&mut p.c, &mut server), takes, "{layer} {keyboard}");
        // On the window, or on nothing at all.
        for (x, y) in [(6, 6), (200, 100)] {
            click(&mut server, 10, SCREEN.1 - 10);
            click(&mut server, x, y);
            a.c.roundtrip(&mut server);
            assert!(
                typed(&mut a.c, &mut server),
                "a click at {x},{y} gives it back"
            );
        }
    }
}

#[test]
fn a_locked_screen_shows_no_layer_and_none_keeps_the_keyboard() {
    let mut server = server();
    let mut p = panel(&mut server);
    let mut wanted = ask(layer::OVERLAY, ALL, (0, 0), YELLOW);
    wanted.keyboard = 1;
    p.map(&mut server, wanted);
    let mut locker = TestClient::connect_trusted(&mut server);
    locker.get_registry();
    locker.roundtrip(&mut server);
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, 10, 10), 0);
    assert!(!typed(&mut p.c, &mut server));
}

/// What one wrong step is answered with.
fn refused(step: impl FnOnce(&mut Panel, Up)) -> (bool, u32) {
    let mut server = server();
    let mut p = panel(&mut server);
    let up = p.asked(&mut server, bar(30));
    step(&mut p, up);
    p.c.pump(&mut server);
    let (object, code) = p.c.error().expect("accepted");
    (object == up.layered, code)
}

#[test]
fn sizes_edges_and_values_that_make_no_sense_are_refused() {
    let unsized_ = refused(|p, up| {
        p.c.anchor(up.layered, CORNER, (0, 10));
        p.c.commit(up.surface);
    });
    assert_eq!(unsized_, (true, error::INVALID_SIZE));
    let edges = refused(|p, up| p.c.anchor(up.layered, 16, (10, 10)));
    assert_eq!(edges, (true, error::INVALID_ANCHOR));
    let keys = refused(|p, up| p.c.interactivity(up.layered, 3));
    assert_eq!(keys, (true, error::INVALID_KEYBOARD_INTERACTIVITY));
    let early = refused(|p, up| {
        let buffer = p.c.buffer(p.s.graphics);
        p.c.attach(up.surface, Some(buffer));
        p.c.commit(up.surface);
    });
    assert_eq!(early, (true, error::INVALID_SURFACE_STATE));
    let serial = refused(|p, up| p.c.ack_layer(up.layered, 9999));
    assert_eq!(serial, (true, error::INVALID_SURFACE_STATE));
}

#[test]
fn a_surface_unfit_to_become_a_layer_surface_is_refused() {
    let twice = refused(|p, up| {
        p.c.layer_surface(p.shell, up.surface, layer::TOP);
    });
    assert_eq!(twice, (false, shell_error::ROLE));
    let beyond = refused(|p, _| {
        let surface = p.c.surface(p.s.graphics);
        p.c.layer_surface(p.shell, surface, 4);
    });
    assert_eq!(beyond, (false, shell_error::INVALID_LAYER));
    let drawn = refused(|p, _| {
        let (surface, _) = p.c.window(p.s.graphics);
        p.c.layer_surface(p.shell, surface, layer::TOP);
    });
    assert_eq!(drawn, (false, shell_error::ALREADY_CONSTRUCTED));
}
