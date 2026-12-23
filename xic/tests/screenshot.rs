//! Screenshots picked by the user, headless: what the picker shows, and the
//! program that is handed the picture.

mod client;

use std::time::Duration;

use client::TestClient;
use layout::{MonitorId, Point, Size};
use xic::backend::Event;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

const PRINT: u32 = 99;
const ESC: u32 = 1;
const ENTER: u32 = 28;
const SHIFT: u32 = 1;
const LEFT: u32 = 0x110;
const SIZE: Size = Size { w: 400, h: 300 };

fn send(server: &mut EventLoop, event: Event) {
    server.input(Input::Backend(event));
}

fn key(server: &mut EventLoop, code: u32) {
    for pressed in [true, false] {
        send(server, Event::Key { code, pressed });
    }
}

fn screen() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    send(&mut server, Event::Resized(SIZE));
    server.turn(Some(Duration::ZERO)).unwrap();
    server
}

fn point(server: &mut EventLoop, x: i32, y: i32) {
    send(server, Event::Pointer { x, y });
}

fn drag(server: &mut EventLoop, from: (i32, i32), to: (i32, i32)) {
    point(server, from.0, from.1);
    let button = |pressed| Event::Button {
        code: LEFT,
        pressed,
    };
    send(server, button(true));
    point(server, to.0, to.1);
}

/// The brightness of a pixel.
fn light(server: &mut EventLoop, x: i32, y: i32) -> u32 {
    let (size, picture) = server.picture();
    let pixel = picture[(y * size.w + x) as usize];
    (pixel & 0xff) + (pixel >> 8 & 0xff) + (pixel >> 16 & 0xff)
}

/// What the only program started was told.
fn told(server: &EventLoop) -> Vec<String> {
    let [shot] = server.spawned() else {
        panic!("{:?}", server.spawned());
    };
    let args = shot.get_args().map(|a| a.to_string_lossy().into_owned());
    args.skip_while(|a| a != "shot").skip(1).collect()
}

#[test]
fn print_dims_the_picture_but_for_the_region_dragged() {
    let mut server = screen();
    let before = light(&mut server, 50, 50);
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    // It dims over some frames.
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    let dimmed = light(&mut server, 50, 50);
    assert!(dimmed < before, "{dimmed} of {before}");
    drag(&mut server, (40, 40), (99, 79));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(light(&mut server, 50, 50), before);
    assert_eq!(light(&mut server, 300, 250), dimmed);
}

#[test]
fn a_region_let_go_of_is_handed_over_and_the_screen_is_as_before() {
    let mut server = screen();
    let (_, before) = server.picture();
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    drag(&mut server, (40, 40), (99, 79));
    let up = Event::Button {
        code: LEFT,
        pressed: false,
    };
    send(&mut server, up);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(told(&server), ["400", "300", "40", "40", "60", "40"]);
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(server.picture().1 == before);
}

#[test]
fn enter_takes_the_monitor_and_escape_nothing() {
    let mut server = screen();
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    key(&mut server, ESC);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(server.spawned().is_empty());
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    key(&mut server, ENTER);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(told(&server), ["400", "300", "0", "0", "400", "300"]);
}

#[test]
fn shift_print_takes_the_monitor_at_once_with_a_flash_not_in_the_picture() {
    let mut server = screen();
    server.input(Input::Set {
        key: "animations".into(),
        value: "on".into(),
    });
    let before = light(&mut server, 50, 50);
    send(&mut server, Event::Modifiers(SHIFT));
    key(&mut server, PRINT);
    send(&mut server, Event::Modifiers(0));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(told(&server), ["400", "300", "0", "0", "400", "300"]);
    assert!(light(&mut server, 50, 50) > before);
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(light(&mut server, 50, 50), before);
}

#[test]
fn the_picture_stays_frozen_while_a_window_draws_on() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    let ((w, h), _) = c.told(window);
    let mut paint = |server: &mut EventLoop, colour| {
        let buffer = c.painted(s.graphics, (w, h), colour);
        c.attach(window.surface, Some(buffer));
        c.commit(window.surface);
        c.roundtrip(server);
        server.turn(Some(Duration::ZERO)).unwrap();
    };
    paint(&mut server, 0x0020_4060);
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    let (_, frozen) = server.picture();
    paint(&mut server, 0x00ff_ffff);
    assert!(server.picture().1 == frozen);
    key(&mut server, ESC);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(server.picture().1 != frozen);
}

#[test]
fn an_open_picker_at_rest_and_a_closed_one_ask_for_no_wakeup() {
    let mut server = screen();
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.sleep_limit(), None);
    key(&mut server, ESC);
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.sleep_limit(), None);
}

#[test]
fn each_monitor_is_frozen_and_the_region_is_cut_from_its_own() {
    let mut server = screen();
    let second = Plug {
        number: 1,
        connector: "DP-1".to_owned(),
        id: MonitorId::new("", "", ""),
        origin: Point { x: SIZE.w, y: 0 },
        window: Size { w: 640, h: 480 },
        scale: 120,
        refresh: 60_000,
    };
    server.plug_monitor(second);
    server.turn(Some(Duration::ZERO)).unwrap();
    let before = server.picture_of(1).1;
    key(&mut server, PRINT);
    server.turn(Some(Duration::ZERO)).unwrap();
    server.advance(Duration::from_secs(1));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(server.picture_of(1).1 != before, "not dimmed");
    // Begun on the second, it ends at that one's edge.
    drag(&mut server, (SIZE.w + 100, 50), (SIZE.w - 100, 149));
    let up = Event::Button {
        code: LEFT,
        pressed: false,
    };
    send(&mut server, up);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(told(&server), ["640", "480", "0", "50", "101", "100"]);
}
