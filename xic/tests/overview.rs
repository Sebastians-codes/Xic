//! The overview's input: what is drawn small takes no client's pointer or
//! keys, and a click there goes to the window under it.

mod client;

use client::{Seen, Shell, TestClient, Window, screen};
use layout::{MonitorId, Point, Size};
use xic::backend::Event;
use xic::config;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::input::touchpad::Gesture;

const LOGO: u32 = 0x40;
const LEFT_BUTTON: u32 = 0x110;
const TAB: u32 = 15;
const ESC: u32 = 1;
const H: u32 = 35;
const PRINT: u32 = 99;
const ALT: u32 = 56;
const MOD1: u32 = 0x08;

fn input(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn key(server: &mut EventLoop, code: u32, held: u32) {
    input(server, Event::Modifiers(held));
    for pressed in [true, false] {
        input(server, Event::Key { code, pressed });
    }
    input(server, Event::Modifiers(0));
}

fn click(server: &mut EventLoop, x: i32, y: i32) {
    input(server, Event::Pointer { x, y });
    for pressed in [true, false] {
        let code = LEFT_BUTTON;
        input(server, Event::Button { code, pressed });
    }
}

struct Open {
    server: EventLoop,
    shell: Shell,
    c: TestClient,
    windows: [Window; 2],
}

/// Two columns, the second focused, and the overview open over them.
fn open() -> Open {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.pointer(s);
    c.keyboard(s);
    let windows = [(); 2].map(|()| {
        let window = c.open_window(&mut server, s);
        c.acknowledge(window.xdg);
        c.commit(window.surface);
        window
    });
    key(&mut server, TAB, LOGO);
    c.roundtrip(&mut server);
    c.seen.clear();
    Open {
        server,
        shell: s,
        c,
        windows,
    }
}

impl Open {
    /// Which of the two has the keyboard, once all is said.
    fn focused(&mut self) -> Option<usize> {
        self.c.roundtrip(&mut self.server);
        let entered = self.c.seen.iter().rev().find_map(|s| match s {
            Seen::Entered { surface, .. } => Some(*surface),
            _ => None,
        })?;
        self.windows.iter().position(|w| w.surface == entered)
    }

    fn heard_keys(&self) -> bool {
        self.c.seen.iter().any(|s| matches!(s, Seen::Key { .. }))
    }
}

#[test]
fn the_overview_takes_the_keys_and_esc_leaves() {
    let mut o = open();
    key(&mut o.server, H, 0);
    assert_eq!(o.focused(), Some(0), "{:?}", o.c.seen);
    assert!(!o.heard_keys(), "{:?}", o.c.seen);
    key(&mut o.server, ESC, 0);
    key(&mut o.server, H, 0);
    o.c.roundtrip(&mut o.server);
    assert!(o.heard_keys(), "{:?}", o.c.seen);
}

#[test]
fn a_click_on_a_window_drawn_small_focuses_it_and_leaves() {
    let mut o = open();
    // Left of the monitor's middle lies the first column, drawn small.
    click(&mut o.server, 1180, 408);
    assert_eq!(o.focused(), Some(0), "{:?}", o.c.seen);
    let button = |s: &Seen| matches!(s, Seen::Button { .. });
    assert!(!o.c.seen.iter().any(button), "{:?}", o.c.seen);
    key(&mut o.server, H, 0);
    o.c.roundtrip(&mut o.server);
    assert!(o.heard_keys(), "it is still open: {:?}", o.c.seen);
}

#[test]
fn a_click_on_nothing_only_leaves() {
    let mut o = open();
    click(&mut o.server, 10, 800);
    key(&mut o.server, H, 0);
    o.c.roundtrip(&mut o.server);
    assert!(o.heard_keys(), "{:?}", o.c.seen);
    assert!(o.focused().is_none_or(|at| at == 1), "{:?}", o.c.seen);
}

#[test]
fn the_pointer_is_over_no_window_while_it_is_drawn_small() {
    let mut o = open();
    input(&mut o.server, Event::Pointer { x: 100, y: 100 });
    input(&mut o.server, Event::Pointer { x: 600, y: 800 });
    o.c.roundtrip(&mut o.server);
    let motion = |s: &Seen| matches!(s, Seen::Motion(..));
    assert!(!o.c.seen.iter().any(motion), "{:?}", o.c.seen);
}

/// A press whose release never came, as when the keyboard and the pointer
/// were taken away meanwhile, holds nothing back afterwards.
#[test]
fn a_release_that_never_came_swallows_no_later_click() {
    let mut o = open();
    let buffer = o.c.painted(o.shell.graphics, (1272, 1592), 0xff);
    o.c.attach(o.windows[1].surface, Some(buffer));
    o.c.commit(o.windows[1].surface);
    o.c.roundtrip(&mut o.server);
    input(&mut o.server, Event::Pointer { x: 10, y: 800 });
    let code = LEFT_BUTTON;
    let pressed = true;
    input(&mut o.server, Event::Button { code, pressed });
    input(&mut o.server, Event::FocusLost);
    input(&mut o.server, Event::PointerLeft);
    key(&mut o.server, TAB, LOGO);
    o.c.roundtrip(&mut o.server);
    o.c.seen.clear();
    click(&mut o.server, 1600, 400);
    o.c.roundtrip(&mut o.server);
    let button = |s: &&Seen| matches!(s, Seen::Button { .. });
    assert_eq!(o.c.seen.iter().filter(button).count(), 2, "{:?}", o.c.seen);
}

/// The overview is one monitor's: keys and clicks on another are that one's
/// apps'.
#[test]
fn another_monitors_keys_go_to_its_app() {
    let mut server = screen();
    let (make, model, serial) = config::ASUS;
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 2560, y: 0 },
        scale: 120,
        refresh: 144_000,
    });
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.keyboard(s);
    c.pointer(s);
    let over = Event::Pointer { x: 100, y: 100 };
    server.input(Input::Monitor(1, over));
    let window = c.open_window(&mut server, s);
    c.acknowledge(window.xdg);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    server.input(Input::Monitor(0, over));
    key(&mut server, TAB, LOGO);
    server.input(Input::Monitor(1, over));
    c.roundtrip(&mut server);
    c.seen.clear();
    key(&mut server, H, 0);
    c.roundtrip(&mut server);
    let heard = c.seen.iter().any(|s| matches!(s, Seen::Key { .. }));
    assert!(heard, "{:?}", c.seen);
    assert!(server.desktop().layout().overview_open());
}

/// The screenshot picker over the overview marks a region or the monitor: no
/// window is where the layout has it.
#[test]
fn the_picker_offers_no_window_that_is_drawn_small() {
    let mut o = open();
    key(&mut o.server, PRINT, 0);
    assert!(o.server.desktop().picking());
    assert_eq!(o.server.desktop().targets(), []);
}

/// Alt held, Tab, Alt let go.
fn alt_tab(server: &mut EventLoop) {
    let alt = |server: &mut EventLoop, pressed: bool| {
        let code = ALT;
        input(server, Event::Key { code, pressed });
        let depressed = if pressed { MOD1 } else { 0 };
        input(server, Event::Modifiers(depressed));
        input(
            server,
            Event::ModifierState {
                depressed,
                latched: 0,
                locked: 0,
                group: 0,
            },
        );
    };
    alt(server, true);
    for pressed in [true, false] {
        input(server, Event::Key { code: TAB, pressed });
    }
    alt(server, false);
}

#[test]
fn alt_tab_closes_the_overview_and_goes_to_the_window_used_before() {
    let mut o = open();
    alt_tab(&mut o.server);
    assert!(!o.server.desktop().layout().overview_open());
    assert_eq!(o.focused(), Some(0), "{:?}", o.c.seen);
}

#[test]
fn alt_tab_while_the_overview_closes_goes_there_too() {
    let mut o = open();
    // With the springs, so that closing takes a while.
    o.server.start_look();
    key(&mut o.server, ESC, 0);
    let layout = o.server.desktop().layout();
    assert!(layout.animating() && !layout.overview_open());
    alt_tab(&mut o.server);
    assert_eq!(o.focused(), Some(0), "{:?}", o.c.seen);
}

/// Fingers that turn a closing overview round hold the monitor it is on, so
/// that it moves once a picture of that one, wherever the focus is.
#[test]
fn four_fingers_move_a_closing_overview_once_a_picture_of_its_monitor() {
    let mut server = screen();
    let (make, model, serial) = config::ASUS;
    server.plug_monitor(Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new(make, model, serial),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 2560, y: 0 },
        scale: 120,
        refresh: 144_000,
    });
    let over = Event::Pointer { x: 100, y: 100 };
    server.input(Input::Monitor(0, over));
    key(&mut server, TAB, LOGO);
    // With the springs from here, so that closing takes a while.
    server.start_look();
    key(&mut server, ESC, 0);
    let layout = server.desktop().layout();
    let name = layout.focused_info().expect("a monitor").name();
    server.input(Input::Monitor(1, over));
    let progress = |server: &EventLoop| server.desktop().layout().overview_progress(&name);
    let gesture = |server: &mut EventLoop, gesture| {
        input(server, Event::Gesture(gesture));
    };
    let toward = [0.0, -5.0];
    gesture(&mut server, Gesture::SwipeBegin { fingers: 4, toward });
    let held = progress(&server);
    server.picture_of(0);
    gesture(&mut server, Gesture::SwipeUpdate([0.0, 10.0]));
    assert_eq!(progress(&server), held);
    server.input(Input::Monitor(0, Event::Frame));
    assert!(progress(&server) < held, "{held:?}");
}

/// What the clients hear of buttons for one click on the focused window.
fn buttons_of_a_click(o: &mut Open) -> usize {
    o.c.roundtrip(&mut o.server);
    o.c.seen.clear();
    let layout = o.server.desktop().layout();
    let placed = layout.focus().and_then(|w| layout.placement(w));
    let at = placed.expect("focused").rect.loc;
    click(&mut o.server, at.x + 2, at.y + 2);
    o.c.roundtrip(&mut o.server);
    let button = |s: &&Seen| matches!(s, Seen::Button { .. });
    o.c.seen.iter().filter(button).count()
}

type Close = (&'static str, fn(&mut EventLoop));

/// A press that has not moved is no drag yet: the keys that leave the
/// overview still do, and the next click is the app's.
#[test]
fn a_button_held_on_a_window_while_the_overview_closes_loses_no_later_click() {
    let esc = |server: &mut EventLoop| key(server, ESC, 0);
    let mod_tab = |server: &mut EventLoop| key(server, TAB, LOGO);
    let closes: [Close; 3] = [("Esc", esc), ("Mod+Tab", mod_tab), ("Alt+Tab", alt_tab)];
    for (name, close) in closes {
        let mut o = open();
        let code = LEFT_BUTTON;
        input(&mut o.server, Event::Pointer { x: 1180, y: 408 });
        input(
            &mut o.server,
            Event::Button {
                code,
                pressed: true,
            },
        );
        close(&mut o.server);
        let open = o.server.desktop().layout().overview_open();
        assert!(!open, "{name}");
        for _ in 0..3 {
            o.server.advance(std::time::Duration::from_secs(2));
            input(&mut o.server, Event::Frame);
        }
        input(
            &mut o.server,
            Event::Button {
                code,
                pressed: false,
            },
        );
        assert_eq!(buttons_of_a_click(&mut o), 2, "{name}");
    }
}
