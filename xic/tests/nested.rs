//! The nested backend end to end, against a fake host: the window appears,
//! frames show the layout, keys drive it, and nothing happens when nothing
//! changes.

mod host;

use std::time::Duration;

use host::Host;
use xic::backend::Event;
use xic::config;
use xic::desktop::Options;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::input::touchpad::Gesture;

const W: i32 = 400;
const H: i32 = 300;
const LOGO: u32 = 0x40;

/// With windows that neither grow in nor slide: these count frames.
fn demo(count: u32) -> (Host, EventLoop) {
    demo_moving(count, false)
}

fn demo_moving(count: u32, animations: bool) -> (Host, EventLoop) {
    let options = Options {
        demo: count,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((W, H), options);
    let value = if animations { "on" } else { "off" };
    server.input(Input::Set {
        key: "animations".into(),
        value: value.into(),
    });
    host.pump(&mut server);
    (host, server)
}

fn press(host: &mut Host, server: &mut EventLoop, mask: u32, code: u32) {
    host.modifiers(mask);
    host.key(code);
    host.modifiers(0);
    host.pump(server);
}

#[test]
fn a_window_titled_xic_appears_with_the_demo_windows_drawn() {
    let (host, server) = demo(2);
    assert_eq!(host.seen.title, "xic");
    assert!(host.seen.server_side_decoration);
    assert_eq!(host.seen.acked, [1]);
    assert_eq!(host.seen.frames.len(), 1);
    assert_eq!(host.seen.frames[0].1, [[0, 0, W, H]]);
    assert_eq!(server.desktop().size(), layout::Size { w: W, h: H });
    // Two half-width columns, the gap between them.
    assert_eq!(host.pixel(20, 20), config::DEMO_COLOURS[0]);
    assert_eq!(host.pixel(W - 20, 20), config::DEMO_COLOURS[1]);
    assert_eq!(host.pixel(0, 0), config::BACKGROUND);
}

#[test]
fn keys_drive_the_layout_and_only_changes_are_redrawn() {
    let (mut host, mut server) = demo(2);
    // The second window is focused and ringed; move focus to the first.
    assert_eq!(host.pixel(W - 6, 20), config::FOCUS_RING);
    press(&mut host, &mut server, LOGO, key::H);
    assert_eq!(host.pixel(5, 20), config::FOCUS_RING);
    assert_eq!(host.pixel(W - 6, 20), config::DEMO_COLOURS[1]);
    let damage = &host.seen.frames.last().unwrap().1;
    let drawn: i32 = damage.iter().map(|d| d[2] * d[3]).sum();
    assert!(!damage.is_empty() && drawn < W * H * 2, "{damage:?}");
    // The other buffer, drawn two frames late, is still right.
    press(&mut host, &mut server, LOGO, key::L);
    press(&mut host, &mut server, LOGO, key::H);
    assert_eq!(host.pixel(5, 20), config::FOCUS_RING);
    assert_eq!(host.pixel(W - 6, 20), config::DEMO_COLOURS[1]);
}

#[test]
fn a_keymap_descriptor_is_taken_and_mod_wheel_steps_workspaces() {
    let (mut host, mut server) = demo(1);
    host.keymap();
    host.enter_pointer();
    host.modifiers(LOGO);
    host.scroll(10);
    host.pump(&mut server);
    assert_eq!(server.desktop().layout().current_workspace().0, 1);
    // Workspace 2 is empty: only the background is left.
    assert_eq!(host.pixel(20, 20), config::BACKGROUND);
    assert_eq!(host.seen.cursor_shape, Some(1));
}

#[test]
fn a_new_size_gets_new_buffers_and_a_full_frame() {
    let (mut host, mut server) = demo(1);
    host.configure(640, 360);
    host.pump(&mut server);
    assert_eq!(host.seen.acked, [1, 2]);
    assert_eq!(host.seen.frames.last().unwrap().1, [[0, 0, 640, 360]]);
    assert_eq!(host.pixel(620, 340), config::DEMO_COLOURS[0]);
}

#[test]
fn a_configure_of_the_same_size_is_acked_and_committed_without_a_frame() {
    let (mut host, mut server) = demo(1);
    host.configure(W, H);
    host.pump(&mut server);
    assert_eq!(host.seen.acked, [1, 2]);
    assert_eq!((host.seen.frames.len(), host.seen.bare_commits), (1, 1));
}

#[test]
fn with_both_buffers_held_the_frame_waits_for_a_release() {
    let (mut host, mut server) = demo(2);
    host.releases = false;
    // Focus moves between two windows in view: one frame each, no scroll.
    press(&mut host, &mut server, LOGO, key::H);
    press(&mut host, &mut server, LOGO, key::L);
    press(&mut host, &mut server, LOGO, key::H);
    // The first frame's buffer was released; two more could be committed.
    assert_eq!(host.seen.frames.len(), 3);
    let first = host.seen.frames[1].0;
    host.release(first);
    host.pump(&mut server);
    assert_eq!(host.seen.frames.len(), 4);
    assert_eq!(host.seen.frames[3].0, first);
}

#[test]
fn scrolling_follows_the_host_frame_by_frame_and_then_stops() {
    let (mut host, mut server) = demo(4);
    let (frames, requests) = (host.seen.frames.len(), host.seen.frame_requests);
    // Two columns to the left: the strip has to scroll.
    host.modifiers(LOGO);
    host.key(key::H);
    host.key(key::H);
    host.modifiers(0);
    host.pump(&mut server);
    let asked = host.seen.frame_requests - requests;
    // A stiff spring: a third of a second at most.
    assert!((3..=22).contains(&asked), "{asked}");
    assert_eq!(host.seen.frames.len() - frames, asked + 1);
    assert!(!server.desktop().animating() && host.seen.callbacks.is_empty());
    assert_eq!(host.pixel(20, 20), config::DEMO_COLOURS[1]);
}

#[test]
fn moving_the_pointer_over_a_window_focuses_it_without_scrolling() {
    let (mut host, mut server) = demo(2);
    host.enter_pointer();
    host.motion(W - 20, 20);
    host.pump(&mut server);
    assert_eq!(host.pixel(W - 6, 20), config::FOCUS_RING);
    host.motion(20, 20);
    host.pump(&mut server);
    assert_eq!(host.pixel(5, 20), config::FOCUS_RING);
    assert_eq!(host.pixel(W - 6, 20), config::DEMO_COLOURS[1]);
    assert_eq!(host.seen.frame_requests, 0);
    host.leave_pointer();
    host.pump(&mut server);
}

#[test]
fn a_held_key_repeats_and_nothing_is_waited_for_after_the_release() {
    let (mut host, mut server) = demo(6);
    host.repeat_info(25, 600);
    host.modifiers(LOGO);
    host.pump(&mut server);
    assert_eq!(server.sleep_limit(), None);
    host.press(key::H, true);
    host.pump(&mut server);
    let first = server.desktop().layout().focus();
    let wait = server.sleep_limit().expect("armed");
    assert!(wait <= Duration::from_millis(600), "{wait:?}");
    server.advance(wait);
    host.pump(&mut server);
    assert_ne!(server.desktop().layout().focus(), first);
    assert!(server.sleep_limit().is_some());
    host.press(key::H, false);
    host.pump(&mut server);
    assert_idle(&mut server);
}

#[test]
fn leaving_the_keyboard_with_a_key_held_leaves_nothing_behind() {
    let (mut host, mut server) = demo(3);
    host.repeat_info(25, 600);
    host.modifiers(LOGO);
    host.press(key::H, true);
    host.pump(&mut server);
    assert!(server.sleep_limit().is_some());
    host.leave_keyboard();
    host.pump(&mut server);
    assert_idle(&mut server);
    // Mod is not stuck: a bare key does nothing.
    let focus = server.desktop().layout().focus();
    host.press(key::H, true);
    host.press(key::H, false);
    host.pump(&mut server);
    assert_eq!(server.desktop().layout().focus(), focus);
}

/// Nothing is ready, nothing is due and nothing is being waited for.
fn assert_idle(server: &mut EventLoop) {
    assert_eq!(server.sleep_limit(), None);
    let mark = server.wakeups().total();
    for _ in 0..3 {
        server.advance(Duration::from_secs(10));
        assert_eq!(server.turn(Some(Duration::ZERO)).unwrap(), 0);
    }
    assert_eq!(server.wakeups().since(mark), 0);
}

#[test]
fn the_overlay_is_drawn_when_toggled_and_idle_stays_idle() {
    let (mut host, mut server) = demo(2);
    press(&mut host, &mut server, LOGO | 0x01, key::O);
    assert_eq!(host.pixel(9, 9), config::OVERLAY_PANEL);
    assert_eq!(host.pixel(0, 0), config::OVERLAY_DAMAGE);
    assert_idle(&mut server);
    press(&mut host, &mut server, LOGO | 0x01, key::O);
    assert_eq!(host.pixel(9, 9), config::DEMO_COLOURS[0]);
    assert_eq!(host.pixel(0, 0), config::BACKGROUND);
}

#[test]
fn settled_means_no_frames_no_requests_and_no_wakeups() {
    let (mut host, mut server) = demo(3);
    press(&mut host, &mut server, LOGO, key::R);
    assert!(host.seen.callbacks.is_empty() && !server.desktop().animating());
    let frames = host.seen.frames.len();
    let requests = host.seen.frame_requests;
    let mark = server.wakeups().total();
    for _ in 0..3 {
        assert_eq!(server.turn(Some(Duration::ZERO)).unwrap(), 0);
    }
    assert_eq!(server.wakeups().since(mark), 0);
    assert_eq!(host.seen.frames.len(), frames);
    assert_eq!(host.seen.frame_requests, requests);
    // A key that does nothing draws nothing.
    press(&mut host, &mut server, 0, key::R);
    assert_eq!(host.seen.frames.len(), frames);
}

#[test]
fn pings_are_answered_and_closing_the_window_quits() {
    let (mut host, mut server) = demo(0);
    host.ping(42);
    host.pump(&mut server);
    assert_eq!(host.seen.pongs, [42]);
    assert!(!server.desktop().wants_to_quit());
    host.close();
    host.pump(&mut server);
    assert!(server.desktop().wants_to_quit());
    server.run().unwrap();
}

#[test]
fn a_host_that_goes_away_ends_the_loop() {
    let (host, mut server) = demo(1);
    drop(host);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(server.desktop().wants_to_quit());
}

#[test]
fn windows_grow_in_frame_by_frame_with_the_host_and_then_stop() {
    let (host, server) = demo_moving(2, true);
    // Each frame asks the host for the next until the windows are whole.
    assert!(
        host.seen.frame_requests >= 3,
        "{}",
        host.seen.frame_requests
    );
    assert!(!server.desktop().animating() && host.seen.callbacks.is_empty());
    assert_eq!(host.pixel(20, 20), config::DEMO_COLOURS[0]);
    assert_eq!(host.pixel(W - 20, 20), config::DEMO_COLOURS[1]);
}

#[test]
fn a_closing_window_shrinks_out_and_its_neighbour_slides_then_all_stops() {
    let (mut host, mut server) = demo_moving(2, true);
    let (frames, requests) = (host.seen.frames.len(), host.seen.frame_requests);
    press(&mut host, &mut server, LOGO, key::Q);
    let asked = host.seen.frame_requests - requests;
    assert!(asked >= 3, "{asked}");
    assert_eq!(host.seen.frames.len() - frames, asked + 1);
    assert!(!server.desktop().animating() && host.seen.callbacks.is_empty());
    // The one left fills the strip.
    assert_eq!(host.pixel(W - 20, 20), config::DEMO_COLOURS[0]);
}

#[test]
fn a_picture_made_mid_swipe_asks_for_the_frame_that_moves_it_on() {
    let options = Options {
        demo: 3,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((640, 480), options);
    host.pump(&mut server);
    let send = |server: &mut EventLoop, gesture| {
        server.input(Input::Backend(Event::Gesture(gesture)));
    };
    let toward = [5.0, 0.0];
    send(&mut server, Gesture::SwipeBegin { fingers: 3, toward });
    send(&mut server, Gesture::SwipeUpdate([5.0, 0.0]));
    server.turn(Some(Duration::ZERO)).unwrap();
    let drawn = server.desktop().layout().dump();
    send(&mut server, Gesture::SwipeUpdate([5.0, 0.0]));
    assert_eq!(server.desktop().layout().dump(), drawn);
    host.pump(&mut server);
    assert_ne!(server.desktop().layout().dump(), drawn);
}
