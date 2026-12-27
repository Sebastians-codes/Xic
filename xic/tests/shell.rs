//! The rest of `xdg_shell` and decorations: popups, and every guard with a
//! request it accepts and one it refuses.

mod client;

use client::{Scenario, Seen, Shell, TestClient, pool_file, screen};
use wire::proto::zxdg_toplevel_decoration_v1::{self, mode};
use wire::proto::{Iface, wl_pointer, wl_seat, wl_shm, wl_surface};
use wire::proto::{xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base};
use xic::config;
use xic::event_loop::{EventLoop, Input};

fn beside_b(act: impl FnOnce(&mut TestClient, Shell)) -> Scenario {
    Scenario::new().client("b").client("a").run(|c| {
        let s = c.shell();
        act(c, s);
    })
}

fn accepts(act: impl FnOnce(&mut TestClient, Shell)) {
    beside_b(act).expect_alive();
}

fn rejects(code: u32, act: impl FnOnce(&mut TestClient, Shell)) {
    let scenario = beside_b(act).expect_error(code).client("b").expect_alive();
    assert_eq!(scenario.connected(), 1);
}

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    (server, c, s)
}

#[test]
fn a_buffer_before_the_first_ack_is_refused() {
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    c.commit(window.surface);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.pump(&mut server);
    let code = c.error().map(|e| e.1);
    assert_eq!(code, Some(xdg_surface::error::UNCONFIGURED_BUFFER));
}

#[test]
fn acknowledging_needs_an_outstanding_serial() {
    let ack = |extra: u32| {
        let (mut server, mut c, s) = setup();
        let window = c.unmapped(s);
        c.commit(window.surface);
        c.pump(&mut server);
        let serial = c.serial(window.xdg) + extra;
        c.send(|out| xdg_surface::req::ack_configure(out, window.xdg, serial));
        c.pump(&mut server);
        c.error().map(|e| e.1)
    };
    assert_eq!(ack(0), None);
    assert_eq!(ack(1000), Some(xdg_surface::error::INVALID_SERIAL));
}

/// The modes a client was told since this was last asked.
fn modes(c: &mut TestClient) -> Vec<u32> {
    let seen = std::mem::take(&mut c.seen);
    let mode = |e: Seen| match e {
        Seen::Decoration(mode) => Some(mode),
        _ => None,
    };
    seen.into_iter().filter_map(mode).collect()
}

/// Where windows have titlebars, and only there, a client may draw its own.
#[test]
fn a_client_draws_its_own_titlebar_only_where_windows_have_them() {
    use mode::{CLIENT_SIDE, SERVER_SIDE};
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    let decoration = c.decorated(s, window);
    c.commit(window.surface);
    c.pump(&mut server);
    let wants = |c: &mut TestClient, mode| {
        c.send(|out| zxdg_toplevel_decoration_v1::req::set_mode(out, decoration, mode));
    };
    wants(&mut c, CLIENT_SIDE);
    c.roundtrip(&mut server);
    assert_eq!(modes(&mut c), [SERVER_SIDE; 2]);
    let titlebars = |server: &mut EventLoop, value: &str| {
        let (key, value) = ("titlebars".into(), value.into());
        server.input(Input::Set { key, value });
    };
    // Those that would have heard as the setting changes.
    titlebars(&mut server, "on");
    c.roundtrip(&mut server);
    assert_eq!(modes(&mut c), [CLIENT_SIDE]);
    wants(&mut c, SERVER_SIDE);
    c.roundtrip(&mut server);
    assert_eq!(modes(&mut c), [SERVER_SIDE]);
    titlebars(&mut server, "off");
    c.roundtrip(&mut server);
    assert_eq!(modes(&mut c), [], "it leaves them to us");
}

/// GTK's never make that object: they draw their own.
#[test]
fn only_a_window_that_leaves_its_titlebar_to_xic_gets_one() {
    let (mut server, mut c, s) = setup();
    let (key, value) = ("titlebars".into(), "on".into());
    server.input(Input::Set { key, value });
    let (bare, left) = (c.unmapped(s), c.unmapped(s));
    let decoration = c.decorated(s, left);
    for window in [bare, left] {
        c.map(&mut server, s, window);
        c.roundtrip(&mut server);
    }
    let high = |c: &TestClient, window| c.told(window).0.1;
    let whole = high(&c, bare);
    assert_eq!(high(&c, left), whole - config::TITLEBAR);
    let set = |c: &mut TestClient, mode| {
        c.send(|out| zxdg_toplevel_decoration_v1::req::set_mode(out, decoration, mode));
    };
    set(&mut c, mode::CLIENT_SIDE);
    c.roundtrip(&mut server);
    assert_eq!(high(&c, left), whole, "it draws its own from now on");
    // As a window that closes does first: not drawn otherwise as it goes.
    c.send(|out| zxdg_toplevel_decoration_v1::req::destroy(out, decoration));
    c.roundtrip(&mut server);
    assert_eq!(high(&c, left), whole);
}

#[test]
fn a_toplevel_outlives_its_decoration() {
    let order = |decoration_first: bool| {
        move |c: &mut TestClient, s: Shell| {
            let window = c.unmapped(s);
            let decoration = c.decorated(s, window);
            if decoration_first {
                c.send(|out| zxdg_toplevel_decoration_v1::req::destroy(out, decoration));
            }
            c.destroy_toplevel(window);
        }
    };
    accepts(order(true));
    rejects(zxdg_toplevel_decoration_v1::error::ORPHANED, order(false));
}

#[test]
fn a_toplevel_has_one_decoration() {
    let two = |count: usize| {
        move |c: &mut TestClient, s: Shell| {
            let window = c.unmapped(s);
            (0..count).for_each(|_| {
                c.decorated(s, window);
            });
        }
    };
    accepts(two(1));
    rejects(
        zxdg_toplevel_decoration_v1::error::ALREADY_CONSTRUCTED,
        two(2),
    );
}

#[test]
fn an_xdg_surface_needs_a_surface_free_of_roles_and_content() {
    let take = |with_buffer: bool, times: usize| {
        move |c: &mut TestClient, s: Shell| {
            let surface = c.surface(s.graphics);
            if with_buffer {
                let buffer = c.buffer(s.graphics);
                c.attach(surface, Some(buffer));
            }
            (0..times).for_each(|_| {
                c.xdg_surface(s, surface);
            });
        }
    };
    accepts(take(false, 1));
    rejects(xdg_wm_base::error::INVALID_SURFACE_STATE, take(true, 1));
    rejects(xdg_wm_base::error::ROLE, take(false, 2));
}

#[test]
fn roles_are_destroyed_from_the_top() {
    let destroy = |which: u8| {
        move |c: &mut TestClient, s: Shell| {
            let window = c.unmapped(s);
            match which {
                0 => c.destroy_toplevel(window),
                1 => c.send(|out| xdg_surface::req::destroy(out, window.xdg)),
                2 => c.send(|out| wl_surface::req::destroy(out, window.surface)),
                _ => c.send(|out| xdg_wm_base::req::destroy(out, s.base)),
            }
        }
    };
    accepts(destroy(0));
    rejects(xdg_surface::error::DEFUNCT_ROLE_OBJECT, destroy(1));
    rejects(wl_surface::error::DEFUNCT_ROLE_OBJECT, destroy(2));
    rejects(xdg_wm_base::error::DEFUNCT_SURFACES, destroy(3));
}

#[test]
fn size_limits_must_not_contradict_each_other() {
    let limits = |min: i32| {
        move |c: &mut TestClient, s: Shell| {
            let window = c.unmapped(s);
            c.send(|out| xdg_toplevel::req::set_max_size(out, window.toplevel, 100, 100));
            c.send(|out| xdg_toplevel::req::set_min_size(out, window.toplevel, min, 10));
            c.commit(window.surface);
        }
    };
    accepts(limits(100));
    rejects(xdg_toplevel::error::INVALID_SIZE, limits(101));
    rejects(xdg_toplevel::error::INVALID_SIZE, limits(-1));
}

fn positioner(c: &mut TestClient, s: Shell, size: i32) -> u32 {
    let id = c.new_object(Iface::XdgPositioner);
    c.send(|out| xdg_wm_base::req::create_positioner(out, s.base, id));
    if size != 0 {
        c.send(|out| xdg_positioner::req::set_size(out, id, size, size));
    }
    c.send(|out| xdg_positioner::req::set_anchor_rect(out, id, 10, 20, 30, 40));
    id
}

/// A popup on `parent`; returns its surface, `xdg_surface` and popup.
fn popup(c: &mut TestClient, s: Shell, parent: u32, positioner: u32) -> [u32; 3] {
    let surface = c.surface(s.graphics);
    let xdg = c.xdg_surface(s, surface);
    let popup = c.new_object(Iface::XdgPopup);
    c.send(|out| xdg_surface::req::get_popup(out, xdg, popup, Some(parent), positioner));
    [surface, xdg, popup]
}

#[test]
fn a_popup_needs_a_complete_positioner() {
    let with = |size: i32| {
        move |c: &mut TestClient, s: Shell| {
            let window = c.unmapped(s);
            let positioner = positioner(c, s, size);
            popup(c, s, window.xdg, positioner);
        }
    };
    accepts(with(5));
    rejects(xdg_wm_base::error::INVALID_POSITIONER, with(0));
    rejects(xdg_positioner::error::INVALID_INPUT, with(-1));
}

#[test]
fn popups_are_destroyed_topmost_first() {
    let chain = |lower_first: bool| {
        move |c: &mut TestClient, s: Shell| {
            let window = c.unmapped(s);
            let p = positioner(c, s, 5);
            let lower = popup(c, s, window.xdg, p);
            let upper = popup(c, s, lower[1], p);
            let order = match lower_first {
                true => [lower[2], upper[2]],
                false => [upper[2], lower[2]],
            };
            for popup in order {
                c.send(|out| xdg_popup::req::destroy(out, popup));
            }
        }
    };
    accepts(chain(false));
    rejects(xdg_wm_base::error::NOT_THE_TOPMOST_POPUP, chain(true));
}

#[test]
fn a_popup_is_placed_shown_with_its_parent_and_dismissed() {
    let (mut server, mut c, s) = setup();
    c.keyboard(s);
    let parent = c.open_window(&mut server, s);
    let p = positioner(&mut c, s, 50);
    let [surface, xdg, object] = popup(&mut c, s, parent.xdg, p);
    // The window got the keyboard: the serial of that may ask for a menu.
    c.roundtrip(&mut server);
    let serial = c.serial;
    c.send(|out| xdg_popup::req::grab(out, object, s.seat, serial));
    c.commit(surface);
    c.pump(&mut server);
    // Centred on the middle of the anchor rectangle.
    assert!(c.seen.contains(&Seen::Placed {
        object,
        at: [0, 15, 50, 50]
    }));
    c.acknowledge(xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(surface, Some(buffer));
    let frame = c.frame(surface);
    c.commit(surface);
    c.pump(&mut server);
    server.frame();
    c.pump(&mut server);
    assert!(c.seen.contains(&Seen::Done(frame)), "{:?}", c.seen);
    assert!(!c.seen.contains(&Seen::PopupDone(object)), "{:?}", c.seen);
    c.send(|out| xdg_popup::req::reposition(out, object, p, 9));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Repositioned(9)));
    // Another window takes focus: the grab ends.
    let mut other = TestClient::connect(&mut server);
    other.get_registry();
    other.roundtrip(&mut server);
    let theirs = other.shell();
    other.open_window(&mut server, theirs);
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::PopupDone(object)));
}

#[test]
fn a_cursor_needs_a_surface_without_another_role() {
    let cursor = |on_window: bool| {
        move |c: &mut TestClient, s: Shell| {
            let pointer = c.new_object(Iface::WlPointer);
            c.send(|out| wl_seat::req::get_pointer(out, s.seat, pointer));
            let surface = match on_window {
                true => c.unmapped(s).surface,
                false => c.surface(s.graphics),
            };
            c.send(|out| wl_pointer::req::set_cursor(out, pointer, 0, Some(surface), 0, 0));
        }
    };
    accepts(cursor(false));
    rejects(wl_pointer::error::ROLE, cursor(true));
}

#[test]
fn there_is_no_touch() {
    rejects(wl_seat::error::MISSING_CAPABILITY, |c, s| {
        let touch = c.new_object(Iface::WlTouch);
        c.send(|out| wl_seat::req::get_touch(out, s.seat, touch));
    });
}

/// A client shrinks its pool after making a buffer; reading it must only
/// cost that client.
#[test]
fn a_pool_truncated_after_create_buffer_ends_only_its_client() {
    let (mut server, mut c, s) = setup();
    let mut other = TestClient::connect(&mut server);
    let file = pool_file(4096);
    let shared = std::fs::File::from(file.try_clone().unwrap());
    let pool = c.pool(s.graphics, file, 4096);
    let buffer = c.buffer_in(pool, [0, 8, 8, 32], wl_shm::format::XRGB8888);
    c.roundtrip(&mut server);
    let mut pixels = Vec::new();
    assert!(server.read_buffer(c.id, buffer, &mut pixels));
    assert_eq!(pixels.len(), 256);
    shared.set_len(0).unwrap();
    assert!(!server.read_buffer(c.id, buffer, &mut pixels));
    c.pump(&mut server);
    assert_eq!(c.error().map(|e| e.1), Some(wl_shm::error::INVALID_FD));
    assert!(c.closed);
    other.get_registry();
    other.roundtrip(&mut server);
}

/// A surface that lost its toplevel but still has popups must not become a
/// popup of one of them: the chain would be a loop. Its role forbids it.
#[test]
fn popups_never_form_a_loop() {
    rejects(xdg_wm_base::error::ROLE, |c, s| {
        let window = c.unmapped(s);
        let p = positioner(c, s, 5);
        let [_, child, _] = popup(c, s, window.xdg, p);
        c.destroy_toplevel(window);
        let again = c.new_object(Iface::XdgPopup);
        c.send(|out| xdg_surface::req::get_popup(out, window.xdg, again, Some(child), p));
    });
}

/// A 100x100 popup hanging right of a point near the screen's right edge of a
/// lone window, with these constraint adjustments: where it is placed.
fn at_the_edge(adjust: u32) -> [i32; 4] {
    let (mut server, mut c, s) = setup();
    let window = c.open_window(&mut server, s);
    let p = positioner(&mut c, s, 100);
    c.send(|out| xdg_positioner::req::set_anchor_rect(out, p, 2540, 10, 0, 0));
    // Gravity bottom right.
    c.send(|out| xdg_positioner::req::set_gravity(out, p, 8));
    c.send(|out| xdg_positioner::req::set_constraint_adjustment(out, p, adjust));
    let [surface, _, object] = popup(&mut c, s, window.xdg, p);
    c.commit(surface);
    c.roundtrip(&mut server);
    let placed = c.seen.iter().find_map(|e| match e {
        Seen::Placed { object: o, at } if *o == object => Some(*at),
        _ => None,
    });
    placed.expect("placed")
}

#[test]
fn a_popup_past_the_edge_is_adjusted_as_the_positioner_allows() {
    // The window starts at (4, 4) of the 2560 wide screen.
    assert_eq!(at_the_edge(0), [2540, 10, 100, 100], "nothing allowed");
    // flip_x
    assert_eq!(at_the_edge(4), [2440, 10, 100, 100]);
    // slide_x
    assert_eq!(at_the_edge(1), [2456, 10, 100, 100]);
    // resize_x
    assert_eq!(at_the_edge(16), [2540, 10, 16, 100]);
    // Flip first, when it helps.
    assert_eq!(at_the_edge(1 | 4 | 16), [2440, 10, 100, 100]);
}
