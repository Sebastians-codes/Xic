//! The pointer goes to the middle of the window a key gave the focus to, or
//! of a monitor it went to that has none.

mod client;

use std::time::Duration;

use client::{Seen, TestClient, pool_file};
use layout::{MonitorId, Point, Size};
use xic::backend::Event;
use xic::config::ASUS;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::server::Settings;

const LOGO: u32 = 0x40;
const ALT: u32 = 56;
const MOD1: u32 = 0x08;
const TAB: u32 = 15;
const SCREEN: Size = Size { w: 800, h: 600 };

struct App {
    c: TestClient,
    pointer: u32,
    surface: u32,
    toplevel: u32,
    /// A buffer as large as the screen.
    full: u32,
}

fn screen() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(SCREEN)));
    server
}

/// A window whose surface is nearly as large as a column.
fn open(server: &mut EventLoop) -> App {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    c.keyboard(s);
    let pointer = c.pointer(s);
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let (w, h) = (360, 560);
    let bytes = SCREEN.w * SCREEN.h * 4;
    let pool = c.pool(s.graphics, pool_file(bytes as u64), bytes);
    let full = c.buffer_in(pool, [0, SCREEN.w, SCREEN.h, SCREEN.w * 4], 1);
    let buffer = c.buffer_in(pool, [0, w, h, w * 4], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    App {
        c,
        pointer,
        surface: window.surface,
        toplevel: window.toplevel,
        full,
    }
}

/// `count` apps, the last one opened focused, with the pointer at rest.
fn apps(count: usize) -> (EventLoop, Vec<App>) {
    let mut server = screen();
    send(&mut server, Event::Pointer { x: 1, y: 1 });
    let mut apps: Vec<App> = (0..count).map(|_| open(&mut server)).collect();
    settle(&mut server);
    for app in &mut apps {
        app.c.roundtrip(&mut server);
        app.c.seen.retain(|e| matches!(e, Seen::Global { .. }));
    }
    (server, apps)
}

fn send(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

/// Lets whatever moves come to rest.
fn settle(server: &mut EventLoop) {
    for _ in 0..100 {
        server.advance(Duration::from_millis(20));
        send(server, Event::Frame);
    }
}

fn key(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        send(server, Event::Key { code, pressed });
    }
}

fn with_super(server: &mut EventLoop, code: u32) {
    send(server, Event::Modifiers(LOGO));
    key(server, code);
    send(server, Event::Modifiers(0));
}

fn alt(server: &mut EventLoop, pressed: bool) {
    send(server, Event::Key { code: ALT, pressed });
    let depressed = if pressed { MOD1 } else { 0 };
    send(server, Event::Modifiers(depressed));
    send(
        server,
        Event::ModifierState {
            depressed,
            latched: 0,
            locked: 0,
            group: 0,
        },
    );
}

fn pointer(server: &mut EventLoop) -> (i32, i32) {
    let at = server.desktop().pointer().expect("a pointer");
    (at.x, at.y)
}

/// The middle of what is on the screen of the focused window, where it is now.
fn middle(server: &mut EventLoop) -> (i32, i32) {
    let focus = server.desktop().layout().focus().expect("a focus");
    let placed = server.desktop().layout().placement(focus).expect("placed");
    let r = placed.rect;
    let (left, right) = (r.loc.x.max(0), r.right().min(SCREEN.w));
    let (top, bottom) = (r.loc.y.max(0), r.bottom().min(SCREEN.h));
    ((left + right) / 2, (top + bottom) / 2)
}

fn entered(app: &mut App, server: &mut EventLoop) -> bool {
    app.c.roundtrip(server);
    let surface = app.surface;
    let seen = &app.c.seen;
    seen.iter()
        .any(|e| matches!(e, Seen::Pointed { surface: s, .. } if *s == surface))
}

#[test]
fn a_key_that_moves_the_focus_takes_the_pointer_along_and_the_app_hears_of_it() {
    let (mut server, mut apps) = apps(2);
    with_super(&mut server, key::H);
    let at = pointer(&mut server);
    settle(&mut server);
    assert_eq!(at, middle(&mut server), "where it came to rest, at once");
    assert!(entered(&mut apps[0], &mut server));
    let relative = |e: &Seen| matches!(e, Seen::Relative(_));
    assert!(!apps[0].c.seen.iter().any(relative));
}

#[test]
fn keys_one_after_another_leave_it_on_the_last_window_and_the_strip_still() {
    let (mut server, _apps) = apps(5);
    for _ in 0..4 {
        with_super(&mut server, key::H);
    }
    settle(&mut server);
    let first = server.desktop().layout().focus();
    for _ in 0..3 {
        with_super(&mut server, key::L);
        server.advance(Duration::from_millis(10));
        send(&mut server, Event::Frame);
    }
    let (focus, at) = (server.desktop().layout().focus(), pointer(&mut server));
    assert_ne!(focus, first);
    settle(&mut server);
    assert_eq!(server.desktop().layout().focus(), focus);
    assert_eq!(pointer(&mut server), at);
    assert_eq!(at, middle(&mut server));
}

#[test]
fn what_the_mouse_or_a_new_window_did_to_the_focus_leaves_it_where_it_is() {
    let (mut server, _apps) = apps(2);
    send(&mut server, Event::Pointer { x: 30, y: 40 });
    assert_eq!(pointer(&mut server), (30, 40), "given by the mouse");
    let _third = open(&mut server);
    settle(&mut server);
    assert_eq!(pointer(&mut server), (30, 40), "given to a new window");
}

#[test]
fn alt_tab_takes_it_along_once_the_choice_is_made() {
    let (mut server, mut apps) = apps(3);
    alt(&mut server, true);
    key(&mut server, TAB);
    key(&mut server, TAB);
    assert_eq!(pointer(&mut server), (1, 1), "still choosing");
    alt(&mut server, false);
    let at = pointer(&mut server);
    settle(&mut server);
    assert_eq!(at, middle(&mut server));
    assert!(entered(&mut apps[0], &mut server));
}

#[test]
fn a_monitor_with_nothing_on_it_gets_it_in_the_middle() {
    let (mut server, _apps) = apps(1);
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(ASUS.0, ASUS.1, ASUS.2),
        window: Size { w: 1000, h: 600 },
        origin: Point { x: SCREEN.w, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    settle(&mut server);
    with_super(&mut server, key::L);
    assert_eq!(pointer(&mut server), (SCREEN.w + 500, 300));
    with_super(&mut server, key::H);
    let at = pointer(&mut server);
    settle(&mut server);
    assert_eq!(at, middle(&mut server), "and back to the window");
}

#[test]
fn a_window_picked_in_the_overview_gets_it_when_it_closes() {
    let (mut server, _apps) = apps(2);
    with_super(&mut server, key::TAB);
    settle(&mut server);
    key(&mut server, key::H);
    assert_eq!(pointer(&mut server), (1, 1), "still picking");
    key(&mut server, key::ENTER);
    let at = pointer(&mut server);
    settle(&mut server);
    assert_eq!(at, middle(&mut server));
}

#[test]
fn a_lock_is_let_go_as_the_focus_leaves_and_holds_again_as_it_comes_back() {
    let (mut server, mut apps) = apps(2);
    with_super(&mut server, key::H);
    with_super(&mut server, key::L);
    settle(&mut server);
    let game = &mut apps[1];
    let [_, lock] = game.c.constrain(true, game.surface, game.pointer, false);
    game.c.roundtrip(&mut server);
    assert!(game.c.seen.contains(&Seen::Hold(lock, true)));
    game.c.seen.clear();
    with_super(&mut server, key::H);
    settle(&mut server);
    game.c.roundtrip(&mut server);
    assert!(game.c.seen.contains(&Seen::Hold(lock, false)));
    let at = pointer(&mut server);
    assert_eq!(at, middle(&mut server));
    game.c.seen.clear();
    with_super(&mut server, key::L);
    settle(&mut server);
    game.c.roundtrip(&mut server);
    assert!(
        game.c.seen.contains(&Seen::Hold(lock, true)),
        "{:?}",
        game.c.seen
    );
}

#[test]
fn a_hand_on_the_mouse_gives_no_window_the_focus_as_it_slides_past() {
    let (mut server, _apps) = apps(5);
    for _ in 0..4 {
        with_super(&mut server, key::H);
    }
    settle(&mut server);
    for _ in 0..3 {
        with_super(&mut server, key::L);
    }
    let focus = server.desktop().layout().focus();
    server.advance(Duration::from_millis(50));
    send(&mut server, Event::Frame);
    let (x, y) = pointer(&mut server);
    send(&mut server, Event::Pointer { x: x + 1, y });
    assert_eq!(server.desktop().layout().focus(), focus, "mid-slide");
    settle(&mut server);
    send(&mut server, Event::Pointer { x, y });
    assert_eq!(server.desktop().layout().focus(), focus, "at rest");
}

#[test]
fn a_fullscreen_game_gets_its_lock_back_as_a_key_returns_to_it() {
    let (mut server, mut apps) = apps(2);
    let game = &mut apps[1];
    let toplevel = game.toplevel;
    game.c
        .send(|out| wire::proto::xdg_toplevel::req::set_fullscreen(out, toplevel, None));
    game.c.roundtrip(&mut server);
    game.c.attach(game.surface, Some(game.full));
    game.c.commit(game.surface);
    game.c.roundtrip(&mut server);
    settle(&mut server);
    let [_, lock] = game.c.constrain(true, game.surface, game.pointer, false);
    game.c.roundtrip(&mut server);
    assert!(game.c.seen.contains(&Seen::Hold(lock, true)));
    for wait in [true, false] {
        game.c.seen.clear();
        with_super(&mut server, key::H);
        if wait {
            settle(&mut server);
        }
        game.c.roundtrip(&mut server);
        assert!(game.c.seen.contains(&Seen::Hold(lock, false)));
        with_super(&mut server, key::L);
        settle(&mut server);
        game.c.roundtrip(&mut server);
        let held = game.c.seen.contains(&Seen::Hold(lock, true));
        assert!(held, "waited {wait}: {:?}", game.c.seen);
    }
}

/// The middle of the focused window, on whichever monitor has it.
fn resting_middle(server: &mut EventLoop) -> Option<(i32, i32)> {
    let layout = server.desktop().layout();
    let r = layout.resting(layout.focus()?)?;
    Some((r.loc.x + r.size.w / 2, r.loc.y + r.size.h / 2))
}

/// Whether the focus is on a window of the monitor below.
fn on_the_lower(server: &mut EventLoop) -> bool {
    resting_middle(server).is_some_and(|(_, y)| y >= SCREEN.h)
}

/// Presses Super, with Shift if `shift`, and a key. A window it leaves the
/// focus on has the pointer in its middle, which then leaves for a corner, so
/// that the next key has to bring it.
fn lands(server: &mut EventLoop, shift: bool, code: u32, what: &str) {
    send(server, Event::Modifiers(LOGO | u32::from(shift)));
    key(server, code);
    send(server, Event::Modifiers(0));
    let at = pointer(server);
    settle(server);
    if let Some(middle) = resting_middle(server) {
        assert_eq!(at, middle, "{what}, shift {shift}");
    }
    // On the same monitor: on another the mouse would take the focus there.
    let top = if at.1 < SCREEN.h { 0 } else { SCREEN.h };
    send(server, Event::Pointer { x: 1, y: top + 1 });
}

/// Two windows stacked in one column, the lower one focused; one more on the
/// next workspace and one on a monitor below.
fn spread_out() -> (EventLoop, Vec<App>) {
    let (mut server, apps) = apps(4);
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(ASUS.0, ASUS.1, ASUS.2),
        window: SCREEN,
        origin: Point { x: 0, y: SCREEN.h },
        scale: 120,
        refresh: 60_000,
    });
    settle(&mut server);
    for _ in 0..12 {
        if on_the_lower(&mut server) {
            break;
        }
        lands(&mut server, true, key::J, "one is taken down");
    }
    for _ in 0..12 {
        if resting_middle(&mut server).is_some_and(|(_, y)| y < SCREEN.h) {
            break;
        }
        lands(&mut server, false, key::K, "and the focus goes back");
    }
    lands(&mut server, true, key::J, "one to the next workspace");
    lands(&mut server, false, key::K, "and back");
    send(&mut server, Event::Modifiers(LOGO | MOD1));
    key(&mut server, key::H);
    send(&mut server, Event::Modifiers(0));
    settle(&mut server);
    send(&mut server, Event::Pointer { x: 1, y: 1 });
    (server, apps)
}

#[test]
fn keys_through_the_workspaces_and_monitors_bring_the_pointer_to_the_focus() {
    for shift in [false, true] {
        let (mut server, _apps) = spread_out();
        let start = server.desktop().layout().focus();
        lands(&mut server, shift, key::K, "within the column");
        lands(&mut server, shift, key::J, "and back");
        lands(&mut server, shift, key::J, "to the next workspace");
        assert_eq!(server.desktop().layout().focus() == start, shift);
        lands(&mut server, shift, key::K, "and back up");
        for _ in 0..12 {
            if on_the_lower(&mut server) {
                break;
            }
            lands(&mut server, shift, key::J, "on the way down");
        }
        assert!(on_the_lower(&mut server), "shift {shift}");
        if shift {
            assert_eq!(server.desktop().layout().focus(), start, "taken along");
        }
    }
}

#[test]
fn a_move_key_with_nowhere_to_go_leaves_the_pointer_where_it_is() {
    let (mut server, _apps) = apps(2);
    let shifted = [key::H, key::K, key::COMMA];
    for (focus, keys) in [(key::H, shifted), (key::L, [key::L, key::K, key::DOT])] {
        with_super(&mut server, focus);
        settle(&mut server);
        let (x, y) = middle(&mut server);
        send(&mut server, Event::Pointer { x: x + 7, y: y + 5 });
        for code in keys {
            send(&mut server, Event::Modifiers(LOGO | 1));
            key(&mut server, code);
            send(&mut server, Event::Modifiers(0));
            settle(&mut server);
            assert_eq!(pointer(&mut server), (x + 7, y + 5), "Shift and {code}");
        }
    }
}
