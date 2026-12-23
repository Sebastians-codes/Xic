//! Which windows are games (SPEC.md, Games).

mod client;

use client::{TestClient, Window, screen};
use wire::proto::wp_content_type_v1::{self as content, type_ as kind};
use wire::proto::{Iface, wp_content_type_manager_v1 as manager, xdg_toplevel};
use xic::event_loop::EventLoop;
use xic::rules::{Rule, Set};

/// With `rules` in place of the shipped ones.
fn open(rules: Option<&'static [Rule]>, app: &str) -> (EventLoop, TestClient, Window) {
    let mut server = screen();
    match rules {
        Some(rules) => server.use_rules(rules),
        None => server.start_look(),
    }
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.unmapped(s);
    c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, app));
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    (server, c, window)
}

/// Says that `surface` shows `what`, from its next commit.
fn typed(c: &mut TestClient, surface: u32, what: u32) {
    let from = c.bound("wp_content_type_manager_v1");
    let id = c.new_object(Iface::WpContentTypeV1);
    c.send(|out| manager::req::get_surface_content_type(out, from, id, surface));
    c.send(|out| content::req::set_content_type(out, id, what));
    c.commit(surface);
}

fn game(server: &EventLoop) -> bool {
    let listed = server.list_windows();
    assert_eq!(listed.lines().count(), 1, "{listed}");
    listed.trim_end().ends_with("  game")
}

#[test]
fn gamescope_and_steam_s_games_are_games_by_the_shipped_rules() {
    for app in ["gamescope", "steam_app_1245620", "steam_app_0"] {
        assert!(game(&open(None, app).0), "{app}");
    }
    for app in ["steam", "brave-browser", "mpv", "steamwebhelper"] {
        assert!(!game(&open(None, app).0), "{app}");
    }
}

#[test]
fn a_window_that_says_it_shows_a_game_is_one() {
    for (what, is) in [
        (kind::GAME, true),
        (kind::VIDEO, false),
        (kind::PHOTO, false),
    ] {
        let (mut server, mut c, window) = open(None, "org.example.app");
        assert!(!game(&server));
        typed(&mut c, window.surface, what);
        c.roundtrip(&mut server);
        assert_eq!(game(&server), is, "{what}");
    }
}

#[test]
fn a_subsurface_may_say_it_for_its_window() {
    let (mut server, mut c, window) = open(None, "org.example.app");
    let graphics = c.shell().graphics;
    let surface = c.surface(graphics);
    c.subsurface(graphics, surface, window.surface);
    typed(&mut c, surface, kind::GAME);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert!(game(&server), "{}", server.list_windows());
}

#[test]
fn a_rule_s_word_goes_before_what_the_window_says() {
    const NOT: &[Rule] = &[Rule {
        app_id: Some("gamescope"),
        set: Set {
            game: Some(false),
            ..Set::NONE
        },
        ..Rule::ANY
    }];
    let (mut server, mut c, window) = open(Some(NOT), "gamescope");
    typed(&mut c, window.surface, kind::GAME);
    c.roundtrip(&mut server);
    assert!(!game(&server));
}
