//! Touchpad gestures: what moves xic's strip and workspaces, and what the
//! client under the pointer hears.

mod client;

use client::{Seen, Shell, TestClient, Window, pool_file, screen};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::touchpad::Gesture;

const LOGO: u32 = 0x40;
const TAB: u32 = 15;
const ESC: u32 = 1;

fn send(server: &mut EventLoop, gesture: Gesture) {
    server.input(Input::Backend(Event::Gesture(gesture)));
}

fn window(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> Window {
    let (w, h) = (600, 400);
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let pool = c.pool(s.graphics, pool_file((w * h * 4) as u64), w * h * 4);
    let buffer = c.buffer_in(pool, [0, w, h, w * 4], 1);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

struct Rig {
    server: EventLoop,
    c: TestClient,
    /// The swipe and the pinch objects.
    hearing: [u32; 2],
    manager: u32,
    windows: Vec<Window>,
}

/// `windows` windows, the pointer over the last, a client that hears gestures.
fn rig(windows: usize) -> Rig {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let pointer = c.pointer(s);
    let manager = c.gestures();
    let hearing = c.hear_gestures(manager, pointer);
    let windows = (0..windows)
        .map(|_| window(&mut server, &mut c, s))
        .collect();
    server.input(Input::Backend(Event::Frame));
    c.roundtrip(&mut server);
    c.seen.clear();
    Rig {
        server,
        c,
        hearing,
        manager,
        windows,
    }
}

impl Rig {
    /// The pointer, put on the focused window.
    fn point(&mut self) {
        let event = Event::Pointer { x: 200, y: 200 };
        self.server.input(Input::Backend(event));
        self.c.roundtrip(&mut self.server);
        self.c.seen.clear();
    }

    fn heard(&mut self) -> Vec<Seen> {
        self.c.roundtrip(&mut self.server);
        let ours = |s: &&Seen| {
            matches!(
                s,
                Seen::GestureBegin { .. } | Seen::GestureUpdate { .. } | Seen::GestureEnd { .. }
            )
        };
        let heard = self.c.seen.iter().filter(ours).cloned().collect();
        self.c.seen.clear();
        heard
    }

    fn view(&self) -> String {
        self.server.desktop().layout().dump()
    }

    fn overview(&self) -> Option<f64> {
        let layout = self.server.desktop().layout();
        let monitor = layout.focused_info().expect("a monitor");
        layout.overview_progress(&monitor.name())
    }

    fn swipe(&mut self, fingers: u32, way: [f64; 2]) {
        let toward = way.map(|v| v.signum() * 5.0 * f64::from(u8::from(v != 0.0)));
        send(&mut self.server, Gesture::SwipeBegin { fingers, toward });
        send(&mut self.server, Gesture::SwipeUpdate(way));
        self.server.input(Input::Backend(Event::Frame));
    }

    fn lift(&mut self) {
        let end = Gesture::SwipeEnd {
            velocity: [0.0; 2],
            cancelled: false,
        };
        send(&mut self.server, end);
    }
}

#[test]
fn three_fingers_sideways_move_the_strip_and_settle_on_a_column() {
    let mut rig = rig(3);
    rig.point();
    let (before, last) = (rig.view(), rig.server.desktop().layout().focus());
    rig.swipe(3, [60.0, 0.0]);
    assert_ne!(rig.view(), before, "held, the view follows");
    rig.lift();
    assert_ne!(rig.server.desktop().layout().focus(), last);
    assert_eq!(rig.heard(), [], "xic's own are not the client's");
}

#[test]
fn three_fingers_up_bring_in_the_workspace_below() {
    let mut rig = rig(1);
    let before = rig.server.desktop().layout().current_workspace().0;
    rig.swipe(3, [0.0, -60.0]);
    rig.lift();
    let now = rig.server.desktop().layout().current_workspace().0;
    assert_ne!(now, before);
}

/// Steps between two pictures are one change of the layout.
#[test]
fn what_is_held_moves_once_a_picture() {
    let mut rig = rig(3);
    rig.swipe(3, [10.0, 0.0]);
    send(&mut rig.server, Gesture::SwipeUpdate([10.0, 0.0]));
    let drawn = rig.view();
    send(&mut rig.server, Gesture::SwipeUpdate([10.0, 0.0]));
    assert_eq!(rig.view(), drawn);
    rig.server.input(Input::Backend(Event::Frame));
    assert_ne!(rig.view(), drawn);
}

#[test]
fn a_picture_made_holds_the_fingers_until_its_frame() {
    let mut rig = rig(3);
    rig.swipe(3, [10.0, 0.0]);
    rig.server.picture();
    let drawn = rig.view();
    send(&mut rig.server, Gesture::SwipeUpdate([10.0, 0.0]));
    assert_eq!(rig.view(), drawn);
    rig.server.input(Input::Backend(Event::Frame));
    assert_ne!(rig.view(), drawn);
}

#[test]
fn a_locked_screen_moves_nothing() {
    let mut rig = rig(3);
    let mut locker = TestClient::connect_trusted(&mut rig.server);
    locker.get_registry();
    locker.roundtrip(&mut rig.server);
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.roundtrip(&mut rig.server);
    assert!(rig.server.server().locked());
    let before = rig.view();
    rig.swipe(3, [60.0, 0.0]);
    rig.lift();
    assert_eq!(rig.view(), before);
}

#[test]
fn four_fingers_up_open_the_overview_as_far_as_they_go() {
    let mut rig = rig(1);
    rig.point();
    rig.swipe(4, [0.0, -10.0]);
    let part = rig.overview().expect("held, it follows");
    assert!(part > 0.0 && part < 1.0, "{part}");
    send(&mut rig.server, Gesture::SwipeUpdate([0.0, -60.0]));
    rig.server.input(Input::Backend(Event::Frame));
    rig.lift();
    assert!(rig.server.desktop().layout().overview_open());
    assert_eq!(rig.heard(), [], "xic's own are not the client's");
}

#[test]
fn four_fingers_let_go_early_leave_the_overview_shut() {
    let mut rig = rig(1);
    rig.swipe(4, [0.0, -5.0]);
    rig.lift();
    assert!(!rig.server.desktop().layout().overview_open());
}

fn key(server: &mut EventLoop, code: u32, held: u32) {
    server.input(Input::Backend(Event::Modifiers(held)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
}

#[test]
fn four_fingers_up_turn_a_closing_overview_round_from_where_it_is() {
    let mut rig = rig(1);
    // With the springs, so that closing takes a while.
    rig.server.start_look();
    rig.swipe(4, [0.0, -80.0]);
    rig.lift();
    rig.server.input(Input::Backend(Event::Frame));
    key(&mut rig.server, TAB, LOGO);
    let closing = rig.overview().expect("still on its way");
    rig.swipe(4, [0.0, -1.0]);
    let turned = rig.overview().expect("held again");
    assert!(turned >= closing, "{closing} {turned}");
    assert!(rig.server.desktop().layout().overview_open());
}

#[test]
fn an_overview_closed_under_the_fingers_stays_closed() {
    let mut rig = rig(1);
    rig.swipe(4, [0.0, -30.0]);
    key(&mut rig.server, ESC, 0);
    send(&mut rig.server, Gesture::SwipeUpdate([0.0, -1.0]));
    rig.server.input(Input::Backend(Event::Frame));
    assert!(!rig.server.desktop().layout().overview_open());
    rig.lift();
    assert!(!rig.server.desktop().layout().overview_open());
}

#[test]
fn other_swipes_go_to_the_client_under_the_pointer() {
    let mut rig = rig(1);
    rig.point();
    rig.swipe(4, [10.0, 0.0]);
    // Heard through, wherever the pointer goes meanwhile.
    let event = Event::Pointer { x: 1200, y: 700 };
    rig.server.input(Input::Backend(event));
    send(&mut rig.server, Gesture::SwipeUpdate([0.0, 1.0]));
    rig.lift();
    let [object, _] = rig.hearing;
    let surface = rig.windows[0].surface;
    let step = |mm: f64| (mm * xic::config::TOUCHPAD_PIXELS_PER_MM * 256.0).round() as i32;
    let expected = [
        Seen::GestureBegin {
            object,
            surface,
            fingers: 4,
        },
        Seen::GestureUpdate {
            object,
            by: (step(10.0), 0),
            scale: 0,
        },
        Seen::GestureUpdate {
            object,
            by: (0, step(1.0)),
            scale: 0,
        },
        Seen::GestureEnd {
            object,
            cancelled: false,
        },
    ];
    assert_eq!(rig.heard(), expected);
}

#[test]
fn a_pinch_goes_to_the_client_under_the_pointer() {
    let mut rig = rig(1);
    rig.point();
    send(&mut rig.server, Gesture::PinchBegin);
    let update = Gesture::PinchUpdate {
        delta: [0.0; 2],
        scale: 1.5,
        rotation: 0.0,
    };
    send(&mut rig.server, update);
    send(&mut rig.server, Gesture::PinchEnd { cancelled: false });
    let [_, object] = rig.hearing;
    let surface = rig.windows[0].surface;
    let expected = [
        Seen::GestureBegin {
            object,
            surface,
            fingers: 2,
        },
        Seen::GestureUpdate {
            object,
            by: (0, 0),
            scale: 384,
        },
        Seen::GestureEnd {
            object,
            cancelled: false,
        },
    ];
    assert_eq!(rig.heard(), expected);
}

#[test]
fn a_pinch_over_no_surface_is_nobodys() {
    let mut rig = rig(1);
    send(&mut rig.server, Gesture::PinchBegin);
    send(&mut rig.server, Gesture::PinchEnd { cancelled: false });
    assert_eq!(rig.heard(), []);
}

/// The other side is every test above, which asks of a pointer.
#[test]
fn gestures_are_asked_of_a_pointer() {
    let mut rig = rig(1);
    let manager = rig.manager;
    let surface = rig.windows[0].surface;
    rig.c.hear_gestures(manager, surface);
    rig.c.pump(&mut rig.server);
    assert_eq!(rig.c.error().map(|(object, _)| object), Some(manager));
}
