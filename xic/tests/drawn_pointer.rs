//! The pointer where xic draws it itself, as on the machine's display: a
//! theme's cursors, our own arrow, a client's cursor surface or none, on
//! every monitor it is on, damaging only where it was and is.

mod client;

use std::fs;
use std::path::Path;

use client::{Scratch, Shell, TestClient, scratch};
use layout::{MonitorId, Point, Rect, Size};
use wire::proto::wl_pointer;
use wire::proto::wp_cursor_shape_device_v1::shape;
use xic::backend::Event;
use xic::backend::xcursor::Themes;
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::render::cpu::{self, Pixels};
use xic::render::scene::{Content, Element, Scene};
use xic::server::Settings;

const SCREEN: Size = Size { w: 800, h: 500 };
/// Where nothing but the pointer is.
const BARE: (i32, i32) = (600, 300);
const ARROW: u32 = 0x12_cd34;
const BEAM: u32 = 0xcd_1234;
const WHITE: u32 = 0xff_ffff;

/// A cursor file with a square picture for each of `sizes`, all of `colour`,
/// pointing a quarter in.
fn cursor_file(sizes: &[u32], colour: u32) -> Vec<u8> {
    let mut out = b"Xcur".to_vec();
    let push = |out: &mut Vec<u8>, words: &[u32]| {
        words.iter().for_each(|w| out.extend(w.to_le_bytes()));
    };
    push(&mut out, &[16, 0x1_0000, sizes.len() as u32]);
    let mut at = 16 + 12 * sizes.len() as u32;
    for &size in sizes {
        push(&mut out, &[0xfffd_0002, size, at]);
        at += 36 + size * size * 4;
    }
    for &size in sizes {
        let hot = size / 4;
        push(
            &mut out,
            &[36, 0xfffd_0002, size, 1, size, size, hot, hot, 0],
        );
        push(
            &mut out,
            &vec![0xff00_0000 | colour; (size * size) as usize],
        );
    }
    out
}

/// A theme with a default cursor and a text one.
fn theme() -> Scratch {
    let icons = scratch("cursors");
    let folder = icons.join("mine/cursors");
    fs::create_dir_all(&folder).unwrap();
    for (name, colour) in [("default", ARROW), ("text", BEAM)] {
        fs::write(folder.join(name), cursor_file(&[24, 48], colour)).unwrap();
    }
    icons
}

fn themes(icons: &Path) -> Themes {
    Themes::new(Some("mine"), icons.to_str(), None)
}

fn screen() -> EventLoop {
    let mut server = EventLoop::headless(Settings::default());
    server.input(Input::Backend(Event::Resized(SCREEN)));
    server
}

fn drawing() -> (EventLoop, Scratch) {
    let icons = theme();
    let mut server = screen();
    server.draw_pointer(themes(&icons), 24);
    (server, icons)
}

fn point(server: &mut EventLoop, (x, y): (i32, i32)) {
    server.input(Input::Backend(Event::Pointer { x, y }));
}

fn scene_of(server: &mut EventLoop, number: u32) -> Scene {
    server.with_pixels_of(number, |scene, _| {
        let mut copy = Scene::default();
        copy.copy_from(scene);
        copy
    })
}

fn pixel(server: &mut EventLoop, number: u32, (x, y): (i32, i32)) -> u32 {
    let (size, pixels) = server.picture_of(number);
    pixels[(y * size.w + x) as usize] & 0x00ff_ffff
}

/// The topmost element's place, if it is a picture.
fn top(server: &mut EventLoop, number: u32) -> Option<Rect> {
    let scene = scene_of(server, number);
    let last: &Element = scene.elements.last()?;
    matches!(last.content, Content::Surface(_)).then_some(last.rect)
}

struct One {
    c: TestClient,
    s: Shell,
    pointer: u32,
}

/// A client whose window the pointer is over.
fn pointed(server: &mut EventLoop) -> One {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let pointer = c.pointer(s);
    c.open_window(server, s);
    c.roundtrip(server);
    point(server, (5, 5));
    c.roundtrip(server);
    One { c, s, pointer }
}

/// A cursor surface of `side` squared white pixels, held `hotspot` in.
fn own_cursor(server: &mut EventLoop, one: &mut One, side: i32, hotspot: (i32, i32)) {
    let surface = one.c.surface(one.s.graphics);
    let (pointer, serial) = (one.pointer, one.c.pointer_serial);
    let (x, y) = hotspot;
    one.c
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(surface), x, y));
    let buffer = one.c.painted(one.s.graphics, (side, side), WHITE);
    one.c.attach(surface, Some(buffer));
    one.c.commit(surface);
    one.c.roundtrip(server);
}

#[test]
fn where_a_host_draws_the_pointer_the_picture_has_none_and_motion_changes_nothing() {
    let mut server = screen();
    let empty = scene_of(&mut server, 0).elements;
    point(&mut server, BARE);
    assert_eq!(scene_of(&mut server, 0).elements, empty);
    point(&mut server, (610, 300));
    assert!(!server.desktop().dirty());
}

#[test]
fn the_themes_arrow_is_topmost_at_the_pointer_less_its_hotspot() {
    let (mut server, _icons) = drawing();
    assert_eq!(top(&mut server, 0), None, "no pointer yet");
    point(&mut server, BARE);
    assert!(server.desktop().dirty());
    assert_eq!(top(&mut server, 0), Some(Rect::new(594, 294, 24, 24)));
    assert_eq!(pixel(&mut server, 0, BARE), ARROW);
    assert_ne!(pixel(&mut server, 0, (593, 300)), ARROW);
    server.input(Input::Backend(Event::PointerLeft));
    assert_eq!(top(&mut server, 0), None);
}

#[test]
fn a_renderer_can_read_the_themes_picture_as_it_reads_a_clients() {
    let (mut server, _icons) = drawing();
    point(&mut server, BARE);
    server.with_pixels(|scene, pixels| {
        let Some(Content::Surface(shown)) = scene.elements.last().map(|e| e.content) else {
            panic!("no pointer");
        };
        let image = pixels.image(shown.key).expect("a picture");
        assert_eq!((image.width, image.height, image.opaque), (24, 24, false));
        let mut row = [0; 24];
        assert!(pixels.read(shown.key, (0, 23), &mut row));
        assert_eq!(row, [0xff00_0000 | ARROW; 24]);
        assert!(!pixels.read(shown.key, (1, 0), &mut row), "past its edge");
        assert!(!pixels.read(shown.key, (0, 24), &mut row));
        assert!(pixels.host(shown.key).is_none());
    });
}

#[test]
fn without_a_theme_it_is_our_own_arrow() {
    let empty = scratch("no-cursors");
    let mut server = screen();
    server.draw_pointer(themes(&empty), 24);
    point(&mut server, BARE);
    assert_eq!(pixel(&mut server, 0, BARE), WHITE);
    assert_eq!(pixel(&mut server, 0, (601, 302)), 0);
    assert_eq!(
        top(&mut server, 0).map(|r| r.loc),
        Some(Point { x: 600, y: 300 })
    );
}

#[test]
fn a_client_gets_the_shape_it_asks_for_and_the_default_for_one_the_theme_lacks() {
    let (mut server, _icons) = drawing();
    let mut one = pointed(&mut server);
    let shapes = one.c.shape_device(one.pointer);
    for (asked, colour) in [(shape::TEXT, BEAM), (shape::GRAB, ARROW)] {
        one.c.set_shape(shapes, one.c.pointer_serial, asked);
        one.c.roundtrip(&mut server);
        assert_eq!(pixel(&mut server, 0, (5, 5)), colour, "{asked}");
    }
}

#[test]
fn a_clients_cursor_surface_is_drawn_by_its_hotspot_and_none_hides_the_pointer() {
    let (mut server, _icons) = drawing();
    let mut one = pointed(&mut server);
    own_cursor(&mut server, &mut one, 8, (2, 3));
    assert_eq!(top(&mut server, 0), Some(Rect::new(3, 2, 8, 8)));
    assert_eq!(pixel(&mut server, 0, (10, 9)), WHITE);
    assert_ne!(pixel(&mut server, 0, (11, 9)), WHITE);
    scene_of(&mut server, 0);
    let (pointer, serial) = (one.pointer, one.c.pointer_serial);
    one.c
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, None, 0, 0));
    one.c.roundtrip(&mut server);
    assert_ne!(pixel(&mut server, 0, (5, 5)), WHITE, "the window below");
    let elements = scene_of(&mut server, 0).elements;
    let pictures = elements
        .iter()
        .filter(|e| matches!(e.content, Content::Surface(_)));
    assert_eq!(pictures.count(), 1, "the window alone");
}

#[test]
fn a_motion_damages_only_where_the_pointer_was_and_is() {
    let (mut server, _icons) = drawing();
    point(&mut server, (100, 100));
    let before = scene_of(&mut server, 0);
    point(&mut server, BARE);
    let after = scene_of(&mut server, 0);
    let mut areas = Vec::new();
    cpu::damage(Some(&before), &after, &mut areas);
    areas.sort_by_key(|r| r.loc.x);
    assert_eq!(
        areas,
        [Rect::new(94, 94, 24, 24), Rect::new(594, 294, 24, 24)]
    );
}

/// A monitor to the right, at twice the scale.
fn beside() -> Plug {
    Plug {
        number: 1,
        connector: "HDMI-A-1".to_owned(),
        id: MonitorId::new("a", "b", "c"),
        window: Size { w: 1000, h: 600 },
        origin: Point { x: SCREEN.w, y: 0 },
        scale: 240,
        refresh: 60_000,
    }
}

#[test]
fn it_is_drawn_on_every_monitor_it_reaches_at_that_monitors_scale() {
    let (mut server, _icons) = drawing();
    server.plug_monitor(beside());
    point(&mut server, BARE);
    assert_eq!(top(&mut server, 1), None, "far from the other");
    // Astride the edge between them.
    point(&mut server, (799, 100));
    assert_eq!(top(&mut server, 0), Some(Rect::new(793, 94, 24, 24)));
    assert_eq!(top(&mut server, 1), Some(Rect::new(-14, 188, 48, 48)));
    server.input(Input::Monitor(1, Event::Pointer { x: 400, y: 200 }));
    assert_eq!(top(&mut server, 0), None);
    assert_eq!(top(&mut server, 1), Some(Rect::new(388, 188, 48, 48)));
}

/// Asks for a cursor surface of `side` white pixels naming `serial`.
fn cursor_naming(server: &mut EventLoop, one: &mut One, serial: u32, side: i32) {
    let surface = one.c.surface(one.s.graphics);
    let pointer = one.pointer;
    one.c
        .send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(surface), 0, 0));
    let buffer = one.c.painted(one.s.graphics, (side, side), WHITE);
    one.c.attach(surface, Some(buffer));
    one.c.commit(surface);
    one.c.roundtrip(server);
}

/// A game hides the pointer, is clicked at for long, then opens its menu:
/// as Xwayland does, it names the pointer's enter.
fn hidden_then_clicked(server: &mut EventLoop) -> (One, u32) {
    let mut one = pointed(server);
    let (pointer, entered) = (one.pointer, one.c.pointer_serial);
    one.c
        .send(|out| wl_pointer::req::set_cursor(out, pointer, entered, None, 0, 0));
    for _ in 0..40 {
        for pressed in [true, false] {
            server.input(Input::Backend(Event::Button {
                code: 0x110,
                pressed,
            }));
        }
    }
    one.c.roundtrip(server);
    assert_ne!(one.c.pointer_serial, entered, "the clicks were sent");
    (one, entered)
}

#[test]
fn a_cursor_naming_the_pointers_enter_is_taken_however_much_input_came_since() {
    let (mut server, _icons) = drawing();
    let (mut one, entered) = hidden_then_clicked(&mut server);
    cursor_naming(&mut server, &mut one, entered, 8);
    assert_eq!(pixel(&mut server, 0, (5, 5)), WHITE);
}

#[test]
fn a_cursor_naming_a_serial_never_sent_to_the_client_is_refused() {
    let (mut server, _icons) = drawing();
    let (mut one, entered) = hidden_then_clicked(&mut server);
    cursor_naming(&mut server, &mut one, entered.wrapping_sub(1), 8);
    assert_ne!(pixel(&mut server, 0, (5, 5)), WHITE);
}
