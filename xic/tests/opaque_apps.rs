//! The apps that stay opaque whatever the opacity settings say (SPEC.md,
//! Look): their text stays solid, and a terminal sees to its own background.

mod client;

use client::{TestClient, screen};
use wire::proto::xdg_toplevel;
use xic::event_loop::{EventLoop, Input};
use xic::render::scene::Content;

/// The opacity of the one client window's surface.
fn opacity(server: &mut EventLoop) -> f32 {
    server.with_pixels(|scene, _| {
        let surface = |e: &&xic::render::scene::Element| matches!(e.content, Content::Surface(_));
        scene
            .elements
            .iter()
            .find(surface)
            .expect("a window")
            .opacity
    })
}

fn set(server: &mut EventLoop, key: &str, value: &str) {
    server.input(Input::Set {
        key: key.to_owned(),
        value: value.to_owned(),
    });
}

#[test]
fn a_listed_app_is_opaque_and_any_other_is_seen_through() {
    for (app_id, opaque) in [
        ("com.mitchellh.ghostty", true),
        ("flow", true),
        ("hyq", true),
        ("microsoft-edge-beta", true),
        ("msedge-_abc-Default", true),
        ("brave-origin", true),
        ("flower", false),
        ("com.mitchellh.ghostty.other", false),
        ("foot", false),
        ("my-brave", false),
    ] {
        let mut server = screen();
        let mut c = TestClient::connect(&mut server);
        c.get_registry();
        c.roundtrip(&mut server);
        let s = c.shell();
        let window = c.open_window(&mut server, s);
        // Grown in: the fade is not what this looks at.
        while server.desktop().animating() {
            server.advance(std::time::Duration::from_millis(16));
            server.frame();
        }
        set(&mut server, "active-opacity", "0.5");
        assert_eq!(opacity(&mut server), 0.5);
        // Named after it was shown, and followed.
        c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, app_id));
        c.roundtrip(&mut server);
        let wanted = if opaque { 1.0 } else { 0.5 };
        assert_eq!(opacity(&mut server), wanted, "{app_id}");
    }
}
