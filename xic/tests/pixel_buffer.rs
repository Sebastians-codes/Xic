//! Buffers of one pixel: drawn as the colour they are, over whatever size
//! the client gives them, with nothing for a renderer to fetch.

mod client;

use client::{Seen, Shell, TestClient, Window, screen};
use wire::proto::{Iface, wp_single_pixel_buffer_manager_v1 as manager, wp_viewport};
use xic::config;
use xic::event_loop::{EventLoop, Input};
use xic::render::scene::Content;

/// Where the first window's surface begins.
const AT: i32 = 4;
const FULL: u32 = u32::MAX;
const HALF: u32 = 0x8000_0000;

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    (server, c, s)
}

fn colour(c: &mut TestClient, [r, g, b, a]: [u32; 4]) -> u32 {
    let made = c.bound("wp_single_pixel_buffer_manager_v1");
    let id = c.new_object(Iface::WlBuffer);
    c.send(|out| manager::req::create_u32_rgba_buffer(out, made, id, r, g, b, a));
    // The buffer outlives what made it.
    c.send(|out| manager::req::destroy(out, made));
    id
}

/// A window that is nothing but `buffer`, stretched to `size`.
fn stretched(
    server: &mut EventLoop,
    c: &mut TestClient,
    s: Shell,
    buffer: u32,
    size: (i32, i32),
) -> Window {
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let viewporter = c.bound("wp_viewporter");
    let viewport = c.viewport(viewporter, window.surface);
    c.send(|out| wp_viewport::req::set_destination(out, viewport, size.0, size.1));
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    assert_eq!(c.error(), None);
    window
}

fn pixel(server: &mut EventLoop, (x, y): (i32, i32)) -> u32 {
    let (size, pixels) = server.picture();
    pixels[((AT + y) * size.w + AT + x) as usize] & 0x00ff_ffff
}

/// How many elements of the scene a renderer has to fetch pixels for.
fn fetched(server: &mut EventLoop) -> usize {
    server.with_pixels(|scene, _| {
        let fetched = |e: &&_| {
            matches!(
                e,
                &xic::render::scene::Element {
                    content: Content::Surface(_),
                    ..
                }
            )
        };
        scene.elements.iter().filter(fetched).count()
    })
}

#[test]
fn a_colour_covers_what_the_viewport_says_and_is_never_a_texture() {
    let (mut server, mut c, s) = setup();
    let red = colour(&mut c, [FULL, 0, HALF, FULL]);
    stretched(&mut server, &mut c, s, red, (30, 20));
    assert_eq!(pixel(&mut server, (0, 0)), 0xff_0080);
    assert_eq!(pixel(&mut server, (29, 19)), 0xff_0080);
    assert_eq!(pixel(&mut server, (30, 0)), config::BACKGROUND);
    assert_eq!(pixel(&mut server, (0, 20)), config::BACKGROUND);
    assert_eq!(fetched(&mut server), 0);
}

#[test]
fn half_a_colour_lets_through_what_is_behind_and_none_shows_nothing() {
    let (mut server, mut c, s) = setup();
    let half = colour(&mut c, [HALF, HALF, HALF, HALF]);
    let window = stretched(&mut server, &mut c, s, half, (30, 20));
    let through = |shift: u32| {
        let under = config::BACKGROUND >> shift & 0xff;
        (0xff + under) / 2
    };
    let seen = pixel(&mut server, (3, 3));
    for shift in [0, 8, 16] {
        let drawn = seen >> shift & 0xff;
        assert!(drawn.abs_diff(through(shift)) <= 1, "{seen:x}");
    }
    let none = colour(&mut c, [0; 4]);
    c.attach(window.surface, Some(none));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(pixel(&mut server, (3, 3)), config::BACKGROUND);
}

#[test]
fn it_is_answered_and_released_as_any_other_buffer() {
    let (mut server, mut c, s) = setup();
    let first = colour(&mut c, [FULL, 0, 0, FULL]);
    let window = stretched(&mut server, &mut c, s, first, (30, 20));
    let then = [[FULL, 0, 0, FULL], [0, FULL, 0, FULL], [0; 4], [0; 4]];
    let made = then.map(|shown| (shown, colour(&mut c, shown)));
    for (shown, next) in made {
        c.seen.clear();
        c.attach(window.surface, Some(next));
        let callback = c.frame(window.surface);
        c.commit(window.surface);
        c.pump(&mut server);
        server.frame();
        server.frame();
        c.roundtrip(&mut server);
        assert!(c.seen.contains(&Seen::Done(callback)), "{shown:?}");
        if shown[1] == FULL {
            assert!(c.seen.iter().any(|e| matches!(e, Seen::Released(_))));
            assert_eq!(pixel(&mut server, (0, 0)), 0x00_ff00);
        }
    }
}

#[test]
fn a_closed_window_of_one_colour_fades_as_others_do() {
    let (mut server, mut c, s) = setup();
    server.input(Input::Set {
        key: "animations".into(),
        value: "on".into(),
    });
    let red = colour(&mut c, [FULL, 0, 0, FULL]);
    let window = stretched(&mut server, &mut c, s, red, (30, 20));
    c.destroy_buffer(red);
    c.destroy_toplevel(window);
    c.pump(&mut server);
    assert_eq!(server.server().remains().len(), 1);
    for _ in 0..100 {
        server.advance(std::time::Duration::from_millis(16));
        server.frame();
    }
    assert!(server.server().remains().is_empty());
}
