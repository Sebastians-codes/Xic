//! Surfaces over the wire: buffers come back, frame callbacks fire for what is
//! visible, subsurfaces wait for their parents, and bad requests end only the
//! client that sent them.

mod client;

use client::{Graphics, Scenario, Seen, TestClient};
use wire::proto::wl_display;
use wire::proto::{wl_region, wl_shm, wl_subcompositor, wl_subsurface, wl_surface};
use xic::event_loop::EventLoop;
use xic::server::Settings;
use xic::surface::region::MAX_OPS;

fn connect() -> (EventLoop, TestClient, Graphics) {
    let mut server = EventLoop::headless(Settings::default());
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let graphics = client.graphics();
    client.roundtrip(&mut server);
    (server, client, graphics)
}

fn has(client: &TestClient, seen: Seen) -> bool {
    client.seen.contains(&seen)
}

fn frame_input(server: &mut EventLoop, client: &mut TestClient) {
    client.pump(server);
    server.frame();
    client.pump(server);
}

#[test]
fn shm_announces_its_formats() {
    let (_, client, _) = connect();
    for format in [wl_shm::format::ARGB8888, wl_shm::format::XRGB8888] {
        assert!(has(&client, Seen::Format(format)));
    }
}

#[test]
fn a_replaced_buffer_is_released() {
    let (mut server, mut c, g) = connect();
    let (surface, first) = c.window(g);
    c.roundtrip(&mut server);
    assert!(!has(&c, Seen::Released(first)), "in use");
    let second = c.buffer(g);
    c.attach(surface, Some(second));
    c.roundtrip(&mut server);
    assert!(!has(&c, Seen::Released(first)), "not committed yet");
    c.commit(surface);
    c.roundtrip(&mut server);
    assert!(has(&c, Seen::Released(first)));
    assert!(!has(&c, Seen::Released(second)));
}

#[test]
fn destroying_a_surface_releases_its_buffer_and_drops_its_callbacks() {
    let (mut server, mut c, g) = connect();
    let (surface, buffer) = c.window(g);
    let callback = c.frame(surface);
    c.commit(surface);
    c.send(|out| wl_surface::req::destroy(out, surface));
    frame_input(&mut server, &mut c);
    assert!(has(&c, Seen::Released(buffer)));
    assert!(has(&c, Seen::Deleted(callback)));
    assert!(!has(&c, Seen::Done(callback)));
}

#[test]
fn a_buffer_destroyed_before_commit_shows_nothing() {
    let (mut server, mut c, g) = connect();
    let (surface, first) = c.window(g);
    let second = c.buffer(g);
    c.attach(surface, Some(second));
    c.destroy_buffer(second);
    c.commit(surface);
    c.show(&mut server, surface, true);
    c.pump(&mut server);
    assert!(has(&c, Seen::Released(first)));
    c.seen.clear();
    let callback = c.frame(surface);
    c.commit(surface);
    frame_input(&mut server, &mut c);
    assert!(!has(&c, Seen::Done(callback)), "unmapped");
}

#[test]
fn a_destroyed_buffer_is_not_released() {
    let (mut server, mut c, g) = connect();
    let (surface, buffer) = c.window(g);
    c.destroy_buffer(buffer);
    c.attach(surface, None);
    c.commit(surface);
    c.roundtrip(&mut server);
    assert!(!has(&c, Seen::Released(buffer)));
}

#[test]
fn frame_callbacks_fire_only_for_visible_surfaces() {
    let (mut server, mut c, g) = connect();
    let (surface, _) = c.window(g);
    let callback = c.frame(surface);
    c.commit(surface);
    frame_input(&mut server, &mut c);
    assert!(!has(&c, Seen::Done(callback)), "nothing shows it");
    c.show(&mut server, surface, true);
    c.pump(&mut server);
    assert!(!has(&c, Seen::Done(callback)), "no frame yet");
    frame_input(&mut server, &mut c);
    assert!(has(&c, Seen::Done(callback)));
    assert!(has(&c, Seen::Deleted(callback)));
    c.show(&mut server, surface, false);
    // Ids are reused: forget the answers that named this one before.
    c.seen.clear();
    let hidden = c.frame(surface);
    c.commit(surface);
    frame_input(&mut server, &mut c);
    assert!(!has(&c, Seen::Done(hidden)));
}

#[test]
fn a_synchronized_subsurface_waits_for_its_parent() {
    let (mut server, mut c, g) = connect();
    let (parent, _) = c.window(g);
    let child = c.surface(g);
    let sub = c.subsurface(g, child, parent);
    let buffer = c.buffer(g);
    c.attach(child, Some(buffer));
    let callback = c.frame(child);
    c.commit(child);
    c.show(&mut server, parent, true);
    frame_input(&mut server, &mut c);
    assert!(!has(&c, Seen::Done(callback)));
    c.commit(parent);
    frame_input(&mut server, &mut c);
    assert!(has(&c, Seen::Done(callback)));
    // Desynchronized, its own commit is enough.
    c.send(|out| wl_subsurface::req::set_desync(out, sub));
    c.seen.clear();
    let own = c.frame(child);
    c.commit(child);
    frame_input(&mut server, &mut c);
    assert!(has(&c, Seen::Done(own)));
}

/// Client "a" does something with its graphics; "b" carries on whatever
/// happens to "a".
fn beside_b(act: impl FnOnce(&mut TestClient, Graphics)) -> Scenario {
    Scenario::new().client("b").client("a").run(|c| {
        let g = c.graphics();
        act(c, g);
    })
}

fn accepts(act: impl FnOnce(&mut TestClient, Graphics)) {
    beside_b(act).expect_alive();
}

fn rejects(code: u32, act: impl FnOnce(&mut TestClient, Graphics)) {
    let scenario = beside_b(act).expect_error(code).client("b").expect_alive();
    assert_eq!(scenario.connected(), 1);
}

#[test]
fn buffer_scale_must_be_positive() {
    accepts(|c, g| {
        let s = c.surface(g);
        c.send(|out| wl_surface::req::set_buffer_scale(out, s, 2));
    });
    rejects(wl_surface::error::INVALID_SCALE, |c, g| {
        let s = c.surface(g);
        c.send(|out| wl_surface::req::set_buffer_scale(out, s, 0));
    });
}

#[test]
fn buffer_transform_must_be_one_of_the_eight() {
    accepts(|c, g| {
        let s = c.surface(g);
        c.send(|out| wl_surface::req::set_buffer_transform(out, s, 7));
    });
    rejects(wl_surface::error::INVALID_TRANSFORM, |c, g| {
        let s = c.surface(g);
        c.send(|out| wl_surface::req::set_buffer_transform(out, s, 8));
    });
}

#[test]
fn buffer_size_must_divide_by_the_scale() {
    let scaled = |scale: i32| {
        move |c: &mut TestClient, g: Graphics| {
            let (s, _) = c.window(g);
            c.send(|out| wl_surface::req::set_buffer_scale(out, s, scale));
            c.commit(s);
        }
    };
    accepts(scaled(4));
    rejects(wl_surface::error::INVALID_SIZE, scaled(3));
}

#[test]
fn attach_offsets_belong_to_the_offset_request() {
    accepts(|c, g| {
        let s = c.surface(g);
        c.send(|out| wl_surface::req::offset(out, s, 1, 1));
        c.commit(s);
    });
    rejects(wl_surface::error::INVALID_OFFSET, |c, g| {
        let s = c.surface(g);
        c.send(|out| wl_surface::req::attach(out, s, None, 1, 0));
    });
}

#[test]
fn only_a_buffer_can_be_attached() {
    accepts(|c, g| {
        c.window(g);
    });
    rejects(wl_display::error::INVALID_OBJECT, |c, g| {
        let s = c.surface(g);
        c.attach(s, Some(s));
    });
}

fn region_of(rectangles: usize) -> impl FnOnce(&mut TestClient, Graphics) {
    move |c, g| {
        let s = c.surface(g);
        let region = c.region(g);
        for _ in 0..rectangles {
            c.send(|out| wl_region::req::add(out, region, 0, 0, 1, 1));
        }
        c.send(|out| wl_surface::req::set_input_region(out, s, Some(region)));
        c.send(|out| wl_surface::req::set_opaque_region(out, s, None));
        c.send(|out| wl_region::req::destroy(out, region));
        c.commit(s);
    }
}

#[test]
fn regions_are_bounded() {
    accepts(region_of(MAX_OPS));
    rejects(wl_display::error::NO_MEMORY, region_of(MAX_OPS + 1));
}

#[test]
fn a_subsurface_tree_is_accepted_and_a_cycle_rejected() {
    let nest = |close: bool| {
        move |c: &mut TestClient, g: Graphics| {
            let [a, b, d] = [(); 3].map(|()| c.surface(g));
            c.subsurface(g, b, a);
            c.subsurface(g, d, b);
            if close {
                c.subsurface(g, a, d);
            }
        }
    };
    accepts(nest(false));
    rejects(wl_subcompositor::error::BAD_PARENT, nest(true));
}

#[test]
fn a_surface_has_one_subsurface_object_at_a_time() {
    let twice = |destroy_first: bool| {
        move |c: &mut TestClient, g: Graphics| {
            let [a, b] = [(); 2].map(|()| c.surface(g));
            let first = c.subsurface(g, b, a);
            if destroy_first {
                c.send(|out| wl_subsurface::req::destroy(out, first));
            }
            c.subsurface(g, b, a);
        }
    };
    accepts(twice(true));
    rejects(wl_subcompositor::error::BAD_SURFACE, twice(false));
}

#[test]
fn restacking_needs_a_sibling_or_the_parent() {
    let place = |stranger: bool| {
        move |c: &mut TestClient, g: Graphics| {
            let [a, b, other] = [(); 3].map(|()| c.surface(g));
            let sub = c.subsurface(g, b, a);
            let beside = if stranger { other } else { a };
            c.send(|out| wl_subsurface::req::place_below(out, sub, beside));
            c.send(|out| wl_subsurface::req::set_position(out, sub, 1, 2));
        }
    };
    accepts(place(false));
    rejects(wl_subsurface::error::BAD_SURFACE, place(true));
}

#[test]
fn a_subsurface_object_outliving_its_surface_is_inert() {
    accepts(|c, g| {
        let [a, b] = [(); 2].map(|()| c.surface(g));
        let sub = c.subsurface(g, b, a);
        c.send(|out| wl_surface::req::destroy(out, b));
        c.send(|out| wl_subsurface::req::set_desync(out, sub));
        c.send(|out| wl_subsurface::req::place_above(out, sub, a));
        c.send(|out| wl_subsurface::req::destroy(out, sub));
    });
}
