//! The pointer's picture hides while the user types and once the mouse rests,
//! on the normal desktop; its focus and place stay as they were.

mod client;
mod host;
#[path = "cursor_hide/keys.rs"]
mod keys;

use std::time::Duration;

use client::{Heard, Seen, TestClient, scratch};
use host::Host;
use layout::Size;
use wire::proto::ext_image_copy_capture_manager_v1::options;
use wire::proto::xdg_toplevel;
use xic::backend::Event;
use xic::backend::xcursor::Themes;
use xic::config::CURSOR_HIDES_AFTER;
use xic::desktop::Options;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::render::scene::{Content, Scene};
use xic::server::Settings;

const LOGO: u32 = 0x40;
const SHIFT: u32 = 42;
const BUTTON: u32 = 0x110;
const BARE: (i32, i32) = (600, 300);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn drawing() -> EventLoop {
    let empty = scratch("no-cursors");
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(Size { w: 800, h: 500 })));
    server.draw_pointer(Themes::new(None, empty.to_str(), None), 24);
    server
}

fn send(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn point(server: &mut EventLoop, (x, y): (i32, i32)) {
    send(server, Event::Pointer { x, y });
}

fn press(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        send(server, Event::Key { code, pressed });
    }
}

fn button(server: &mut EventLoop, pressed: bool) {
    send(
        server,
        Event::Button {
            code: BUTTON,
            pressed,
        },
    );
}

/// Time passes, and what falls due is done, as the loop does.
fn wait(server: &mut EventLoop, by: u64) {
    server.advance(ms(by));
    server.input(Input::Due);
}

/// Whether the monitor's picture has the pointer on top.
fn shown(server: &mut EventLoop) -> bool {
    let pointer = server.desktop().pointer().expect("a pointer");
    server.with_pixels(|scene: &Scene, _| {
        scene.elements.last().is_some_and(|e| {
            matches!(e.content, Content::Surface(_))
                && (e.rect.loc.x, e.rect.loc.y) == (pointer.x, pointer.y)
        })
    })
}

#[test]
fn a_mouse_at_rest_for_three_seconds_hides_it_and_wakes_the_loop_once() {
    let mut server = drawing();
    point(&mut server, BARE);
    assert!(shown(&mut server));
    assert_eq!(server.sleep_limit(), Some(ms(3000)));
    wait(&mut server, 2999);
    assert!(shown(&mut server));
    wait(&mut server, 1);
    assert!(!shown(&mut server));
    assert_eq!(server.sleep_limit(), None, "nothing more to wake for");
}

#[test]
fn a_motion_keeps_it_without_setting_the_wake_anew() {
    let mut server = drawing();
    point(&mut server, BARE);
    wait(&mut server, 2000);
    point(&mut server, (610, 300));
    assert_eq!(server.sleep_limit(), Some(ms(1000)), "left to run out");
    wait(&mut server, 1000);
    assert!(shown(&mut server));
    assert_eq!(server.sleep_limit(), Some(ms(2000)), "from the last motion");
    wait(&mut server, 2000);
    assert!(!shown(&mut server));
}

#[test]
fn typing_hides_it_at_once_and_motion_a_button_or_a_scroll_shows_it() {
    let back: [fn(&mut EventLoop); 3] = [
        |s| point(s, BARE),
        |s| {
            button(s, true);
            button(s, false);
        },
        |s| {
            send(
                s,
                Event::Axis {
                    horizontal: false,
                    value: 2560,
                    v120: 120,
                    finger: false,
                },
            )
        },
    ];
    for show in back {
        let mut server = drawing();
        point(&mut server, BARE);
        press(&mut server, key::Q);
        assert!(!shown(&mut server));
        assert_eq!(server.sleep_limit(), None);
        show(&mut server);
        assert!(shown(&mut server));
        assert_eq!(server.sleep_limit(), Some(ms(3000)));
    }
}

#[test]
fn a_modifier_alone_and_a_bind_of_xics_do_not_hide_it() {
    let mut server = drawing();
    point(&mut server, BARE);
    press(&mut server, SHIFT);
    assert!(shown(&mut server));
    send(&mut server, Event::Modifiers(LOGO));
    press(&mut server, key::H);
    send(&mut server, Event::Modifiers(0));
    assert!(shown(&mut server));
}

#[test]
fn a_held_button_keeps_it_and_its_release_starts_the_three_seconds() {
    let mut server = drawing();
    point(&mut server, BARE);
    button(&mut server, true);
    press(&mut server, key::Q);
    assert!(shown(&mut server), "typed while dragging");
    wait(&mut server, 5000);
    assert!(shown(&mut server));
    button(&mut server, false);
    wait(&mut server, 2999);
    assert!(shown(&mut server));
    wait(&mut server, 1);
    assert!(!shown(&mut server));
}

#[test]
fn while_a_screenshot_is_picked_it_stays() {
    let mut server = drawing();
    point(&mut server, BARE);
    press(&mut server, key::PRINT);
    assert!(server.desktop().picking());
    wait(&mut server, 5000);
    assert!(shown(&mut server));
}

struct One {
    c: TestClient,
    toplevel: u32,
    surface: u32,
    pointer: u32,
}

/// A client whose window the pointer is over.
fn pointed(server: &mut EventLoop) -> One {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.keyboard(s);
    let pointer = c.pointer(s);
    let window = c.open_window(server, s);
    c.roundtrip(server);
    point(server, (5, 5));
    c.roundtrip(server);
    One {
        c,
        toplevel: window.toplevel,
        surface: window.surface,
        pointer,
    }
}

#[test]
fn hiding_tells_the_client_under_it_nothing_and_motion_goes_on_from_there() {
    let mut server = drawing();
    let mut one = pointed(&mut server);
    one.c.seen.clear();
    press(&mut server, key::Q);
    wait(&mut server, 5000);
    one.c.roundtrip(&mut server);
    let crossed = |e: &Seen| matches!(e, Seen::Pointed { .. } | Seen::Unpointed(_));
    assert!(!one.c.seen.iter().any(crossed), "{:?}", one.c.seen);
    assert_eq!(server.desktop().pointer().map(|p| (p.x, p.y)), Some((5, 5)));
    point(&mut server, (6, 5));
    one.c.roundtrip(&mut server);
    assert!(!one.c.seen.iter().any(crossed), "{:?}", one.c.seen);
    assert!(shown(&mut server));
}

#[test]
fn over_a_fullscreen_window_nothing_changes() {
    let mut server = drawing();
    let mut one = pointed(&mut server);
    let toplevel = one.toplevel;
    one.c
        .send(|out| xdg_toplevel::req::set_fullscreen(out, toplevel, None));
    one.c.roundtrip(&mut server);
    let elements = |server: &mut EventLoop| server.with_pixels(|s: &Scene, _| s.elements.len());
    let drawn = elements(&mut server);
    press(&mut server, key::Q);
    wait(&mut server, 5000);
    assert_eq!(elements(&mut server), drawn);
}

#[test]
fn a_locked_pointer_keeps_the_games_own_cursor() {
    let mut server = drawing();
    let mut one = pointed(&mut server);
    let [_, lock] = one.c.constrain(true, one.surface, one.pointer, false);
    one.c.roundtrip(&mut server);
    assert!(one.c.seen.contains(&Seen::Hold(lock, true)));
    press(&mut server, key::Q);
    wait(&mut server, 5000);
    assert!(shown(&mut server));
}

#[test]
fn a_share_that_paints_cursors_gets_a_picture_as_it_hides() {
    const JUNK: u32 = 0x00ab_cdef;
    let mut server = EventLoop::headless(Settings::default());
    send(&mut server, Event::Resized(Size { w: 64, h: 48 }));
    let empty = scratch("no-cursors-shared");
    server.capture_pointer(Themes::new(None, empty.to_str(), None), 8);
    point(&mut server, (10, 10));
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let graphics = c.graphics();
    let globals = c.capture_globals();
    c.roundtrip(&mut server);
    let session = c.capture_session(globals, options::PAINT_CURSORS);
    c.heard(&mut server, session);
    let size = (64, 48);
    let take = |c: &mut TestClient| {
        let (buffer, _) = c.picture(graphics, size, JUNK);
        let frame = c.capture_frame(session);
        c.attach_capture(frame, buffer);
        c.take(frame);
        frame
    };
    let first = take(&mut c);
    c.heard(&mut server, first);
    c.end_frame(first);
    let second = take(&mut c);
    assert!(!c.heard(&mut server, second).contains(&Heard::Ready));
    wait(&mut server, 3000);
    let heard = c.heard(&mut server, second);
    assert_eq!(heard.last(), Some(&Heard::Ready), "{heard:?}");
}

#[test]
fn a_host_is_told_to_show_no_cursor_and_then_its_own_again() {
    let options = Options {
        demo: 1,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((640, 360), options);
    host.pump(&mut server);
    host.enter_pointer();
    host.motion(20, 20);
    host.pump(&mut server);
    wait(&mut server, 3000);
    host.pump(&mut server);
    assert_eq!(host.sharing.cursor.map(|c| c.0), Some(None));
    host.seen.cursor_shape = None;
    host.motion(21, 20);
    host.pump(&mut server);
    assert_eq!(host.seen.cursor_shape, Some(1));
}

#[test]
fn a_pointer_taken_to_the_focus_by_a_key_stays_hidden() {
    let mut server = drawing();
    let mut first = pointed(&mut server);
    let s = first.c.shell();
    first.c.open_window(&mut server, s);
    press(&mut server, key::Q);
    let before = server.desktop().pointer();
    send(&mut server, Event::Modifiers(LOGO));
    press(&mut server, key::H);
    send(&mut server, Event::Modifiers(0));
    assert_ne!(server.desktop().pointer(), before, "it did jump");
    assert!(!shown(&mut server));
    // Whatever else it waits for, it is not to hide what already is.
    assert!(
        server
            .sleep_limit()
            .is_none_or(|left| left > CURSOR_HIDES_AFTER)
    );
}

#[test]
fn a_game_that_lets_the_pointer_go_shows_it_at_once_and_for_three_seconds() {
    let mut server = drawing();
    let mut one = pointed(&mut server);
    let [_, lock] = one.c.constrain(true, one.surface, one.pointer, false);
    one.c.roundtrip(&mut server);
    press(&mut server, key::Q);
    wait(&mut server, 5000);
    // Its inventory or menu opens.
    one.c.unconstrain(true, lock);
    one.c.roundtrip(&mut server);
    assert!(shown(&mut server));
    wait(&mut server, 2999);
    assert!(shown(&mut server));
    wait(&mut server, 1);
    assert!(!shown(&mut server));
}

#[test]
fn leaving_fullscreen_with_the_mouse_long_at_rest_shows_it() {
    let mut server = drawing();
    let mut one = pointed(&mut server);
    let toplevel = one.toplevel;
    one.c
        .send(|out| xdg_toplevel::req::set_fullscreen(out, toplevel, None));
    one.c.roundtrip(&mut server);
    wait(&mut server, 5000);
    one.c
        .send(|out| xdg_toplevel::req::unset_fullscreen(out, toplevel));
    one.c.roundtrip(&mut server);
    assert!(shown(&mut server));
    wait(&mut server, 3000);
    assert!(!shown(&mut server));
}

#[test]
fn caps_lock_hides_it_as_typing_does_only_while_it_is_escape_or_backspace() {
    for (caps, types) in [
        (None, true),
        (Some("backspace"), true),
        (Some("ctrl"), false),
        (Some("none"), false),
    ] {
        let mut server = drawing();
        if let Some(caps) = caps {
            let (key, value) = ("caps-lock".into(), caps.into());
            server.input(Input::Set { key, value });
        }
        point(&mut server, BARE);
        press(&mut server, key::CAPSLOCK);
        assert_eq!(shown(&mut server), !types, "{caps:?}");
    }
}
