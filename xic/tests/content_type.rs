//! `content-type-v1`: what a surface says it shows is kept from its next
//! commit on, and forgotten with the object.

mod client;

use client::{TestClient, Window, screen};
use wire::proto::wp_content_type_v1::{self as content, type_ as kind};
use wire::proto::{Iface, wl_surface, wp_content_type_manager_v1 as manager};
use xic::event_loop::EventLoop;

fn setup() -> (EventLoop, TestClient, Window, u32) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    let made = typed(&mut c, window.surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    (server, c, window, made)
}

fn typed(c: &mut TestClient, surface: u32) -> u32 {
    let from = c.bound("wp_content_type_manager_v1");
    let id = c.new_object(Iface::WpContentTypeV1);
    c.send(|out| manager::req::get_surface_content_type(out, from, id, surface));
    id
}

#[test]
fn the_kind_takes_effect_with_a_commit_and_goes_with_the_object() {
    let (mut server, mut c, window, id) = setup();
    let game = format!("Game:{}", window.surface);
    c.send(|out| content::req::set_content_type(out, id, kind::GAME));
    c.roundtrip(&mut server);
    assert!(!server.dump().contains(&game), "not committed yet");
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert!(server.dump().contains(&game), "{}", server.dump());
    c.send(|out| content::req::destroy(out, id));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert!(!server.dump().contains(&game));
    typed(&mut c, window.surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
}

#[test]
fn a_second_object_and_an_unknown_kind_are_errors_and_a_gone_surface_is_not() {
    let (mut server, mut c, window, _) = setup();
    typed(&mut c, window.surface);
    c.pump(&mut server);
    let code = c.error().map(|e| e.1);
    assert_eq!(code, Some(manager::error::ALREADY_CONSTRUCTED));

    let (mut server, mut c, _, id) = setup();
    c.send(|out| content::req::set_content_type(out, id, 4));
    c.pump(&mut server);
    assert!(c.error().is_some());

    let (mut server, mut c, window, _) = setup();
    let graphics = c.shell().graphics;
    let surface = c.surface(graphics);
    let id = typed(&mut c, surface);
    c.send(|out| wl_surface::req::destroy(out, surface));
    c.send(|out| content::req::set_content_type(out, id, kind::VIDEO));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
}
