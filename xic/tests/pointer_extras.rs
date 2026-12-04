//! Client cursors, and drag and drop between clients.

mod client;

use std::io::{Read, Write};

use client::{Seen, Shell, TestClient, screen};
use wire::proto::wl_data_device_manager::dnd_action::{COPY, MOVE};
use wire::proto::wp_cursor_shape_device_v1;
use wire::proto::{wl_data_device, wl_data_offer, wl_pointer};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Cursor;

const LEFT_BUTTON: u32 = 0x110;
/// The left window of two covers this point; the right one that.
const LEFT: (i32, i32) = (5, 5);
const RIGHT: (i32, i32) = (1283, 5);

struct One {
    c: TestClient,
    s: Shell,
    pointer: u32,
    manager: u32,
    device: u32,
    surface: u32,
}

fn open(server: &mut EventLoop) -> One {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let [manager, device] = c.clipboard(s);
    let pointer = c.pointer(s);
    let surface = c.open_window(server, s).surface;
    c.roundtrip(server);
    One {
        c,
        s,
        pointer,
        manager,
        device,
        surface,
    }
}

fn move_to(server: &mut EventLoop, (x, y): (i32, i32), clients: &mut [&mut One]) {
    server.input(Input::Backend(Event::Pointer { x, y }));
    for one in clients {
        one.c.roundtrip(server);
    }
}

fn button(server: &mut EventLoop, pressed: bool, clients: &mut [&mut One]) {
    let code = LEFT_BUTTON;
    server.input(Input::Backend(Event::Button { code, pressed }));
    for one in clients {
        one.c.roundtrip(server);
    }
}

/// Two clients side by side, `a` left; the pointer over `a`.
fn pair() -> (EventLoop, One, One) {
    let mut server = screen();
    let mut a = open(&mut server);
    let mut b = open(&mut server);
    // Each window is only 4x4: the left one first.
    move_to(&mut server, LEFT, &mut [&mut a, &mut b]);
    assert!(a.c.seen.iter().any(|e| matches!(e, Seen::Pointed { .. })));
    (server, a, b)
}

#[test]
fn the_client_under_the_pointer_sets_its_shape_and_another_cannot() {
    let (mut server, mut a, mut b) = pair();
    let shapes = a.c.shape_device(a.pointer);
    let others = b.c.shape_device(b.pointer);
    let text = wp_cursor_shape_device_v1::shape::TEXT;
    b.c.set_shape(others, b.c.pointer_serial, text);
    b.c.roundtrip(&mut server);
    assert_eq!(server.server().shared.cursor, Cursor::Default);
    a.c.set_shape(shapes, a.c.pointer_serial, text);
    a.c.roundtrip(&mut server);
    assert_eq!(server.server().shared.cursor, Cursor::Shape(text));
    // Moving off it gives the usual one back.
    move_to(&mut server, (600, 600), &mut [&mut a]);
    assert_eq!(server.server().shared.cursor, Cursor::Default);
}

#[test]
fn a_cursor_shape_that_does_not_exist_is_an_error() {
    let (mut server, mut a, _b) = pair();
    let shapes = a.c.shape_device(a.pointer);
    a.c.set_shape(shapes, a.c.pointer_serial, 99);
    a.c.pump(&mut server);
    let code = wp_cursor_shape_device_v1::error::INVALID_SHAPE;
    assert_eq!(a.c.error(), Some((shapes, code)));
}

#[test]
fn a_cursor_surface_or_none_replaces_the_pointer_and_a_window_cannot() {
    let (mut server, mut a, _b) = pair();
    let (pointer, serial) = (a.pointer, a.c.pointer_serial);
    let (cursor, _) = a.c.window(a.s.graphics);
    a.c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(cursor), 1, 2));
    a.c.roundtrip(&mut server);
    let shown = server.server().shared.cursor;
    assert!(matches!(
        shown,
        Cursor::Surface {
            hotspot: (1, 2),
            ..
        }
    ));
    let mut pixels = Vec::new();
    assert_eq!(server.cursor_image(&mut pixels), Some((4, 4)));
    a.c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, None, 0, 0));
    a.c.roundtrip(&mut server);
    assert_eq!(server.server().shared.cursor, Cursor::Hidden);
    let window = a.surface;
    a.c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(window), 0, 0));
    a.c.pump(&mut server);
    assert_eq!(a.c.error(), Some((pointer, wl_pointer::error::ROLE)));
}

/// `a` presses and starts dragging a text.
fn dragging() -> (EventLoop, One, One, u32) {
    let (mut server, mut a, mut b) = pair();
    button(&mut server, true, &mut [&mut a]);
    let source = a.c.drag_source(a.manager, "text/plain");
    let (device, surface, serial) = (a.device, a.surface, a.c.pointer_serial);
    a.c.send(|out| {
        wl_data_device::req::start_drag(out, device, Some(source), surface, None, serial)
    });
    a.c.roundtrip(&mut server);
    b.c.seen.clear();
    (server, a, b, source)
}

fn entered(one: &One) -> u32 {
    let found = one.c.seen.iter().find_map(|e| match e {
        Seen::DragEnter { offer, .. } => *offer,
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no drag: {:?}", one.c.seen))
}

fn accept(server: &mut EventLoop, b: &mut One, offer: u32) {
    b.c.send(|out| wl_data_offer::req::accept(out, offer, 0, Some("text/plain")));
    b.c.send(|out| wl_data_offer::req::set_actions(out, offer, COPY | MOVE, MOVE));
    b.c.roundtrip(server);
}

#[test]
fn a_drag_is_dropped_on_a_client_that_takes_it_and_finishes() {
    let (mut server, mut a, mut b, source) = dragging();
    move_to(&mut server, RIGHT, &mut [&mut b, &mut a]);
    let offer = entered(&b);
    assert!(b.c.seen.contains(&Seen::SourceActions(COPY | MOVE)));
    accept(&mut server, &mut b, offer);
    a.c.roundtrip(&mut server);
    assert!(b.c.seen.contains(&Seen::Action(offer, MOVE)));
    assert!(a.c.seen.contains(&Seen::Action(source, MOVE)));
    button(&mut server, false, &mut [&mut a, &mut b]);
    assert!(b.c.seen.contains(&Seen::Dropped));
    assert!(a.c.seen.contains(&Seen::Performed(source)));
    let (mut reader, writer) = std::io::pipe().unwrap();
    b.c.send(|out| wl_data_offer::req::receive(out, offer, "text/plain", writer.into()));
    b.c.pump(&mut server);
    a.c.roundtrip(&mut server);
    let mut into = std::fs::File::from(a.c.fds.remove(0));
    into.write_all(b"dragged").unwrap();
    drop(into);
    let mut got = String::new();
    reader.read_to_string(&mut got).unwrap();
    assert_eq!(got, "dragged");
    b.c.send(|out| wl_data_offer::req::finish(out, offer));
    b.c.roundtrip(&mut server);
    a.c.roundtrip(&mut server);
    assert!(a.c.seen.contains(&Seen::Finished(source)));
    assert!(!a.c.seen.contains(&Seen::Cancelled(source)));
}

#[test]
fn a_drag_nobody_takes_is_cancelled() {
    let (mut server, mut a, mut b, source) = dragging();
    move_to(&mut server, RIGHT, &mut [&mut b]);
    let offer = entered(&b);
    button(&mut server, false, &mut [&mut a, &mut b]);
    assert!(!b.c.seen.contains(&Seen::Dropped));
    assert!(b.c.seen.contains(&Seen::DragLeave));
    assert!(a.c.seen.contains(&Seen::Cancelled(source)));
    // And finishing what was never dropped is an error.
    b.c.send(|out| wl_data_offer::req::finish(out, offer));
    b.c.pump(&mut server);
    let code = wl_data_offer::error::INVALID_FINISH;
    assert_eq!(b.c.error(), Some((offer, code)));
}

#[test]
fn a_drag_needs_the_serial_of_a_held_button() {
    let (mut server, mut a, _b) = pair();
    let source = a.c.drag_source(a.manager, "text/plain");
    let (device, surface, serial) = (a.device, a.surface, a.c.pointer_serial);
    a.c.send(|out| {
        wl_data_device::req::start_drag(out, device, Some(source), surface, None, serial)
    });
    a.c.roundtrip(&mut server);
    assert!(a.c.seen.contains(&Seen::Cancelled(source)));
    assert!(!server.server().dragging());
}

#[test]
fn an_unknown_drag_action_is_an_error() {
    let (mut server, mut a, _b, _) = dragging();
    let source = a.c.source(a.manager, &["a"]);
    a.c.send(|out| wire::proto::wl_data_source::req::set_actions(out, source, 8));
    a.c.pump(&mut server);
    let code = wire::proto::wl_data_source::error::INVALID_ACTION_MASK;
    assert_eq!(a.c.error(), Some((source, code)));
}

#[test]
fn a_cursor_surface_gets_frame_callbacks_only_while_it_is_the_cursor() {
    let (mut server, mut a, _b) = pair();
    let (pointer, serial) = (a.pointer, a.c.pointer_serial);
    let (cursor, _) = a.c.window(a.s.graphics);
    a.c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(cursor), 0, 0));
    let shown = a.c.frame(cursor);
    a.c.commit(cursor);
    a.c.pump(&mut server);
    server.frame();
    server.frame();
    a.c.roundtrip(&mut server);
    assert!(a.c.seen.contains(&Seen::Done(shown)));
    // Off the window it is no longer the cursor.
    move_to(&mut server, (600, 600), &mut [&mut a]);
    // The callback's id is used again.
    a.c.seen.clear();
    let hidden = a.c.frame(cursor);
    a.c.commit(cursor);
    a.c.pump(&mut server);
    server.frame();
    server.frame();
    a.c.roundtrip(&mut server);
    assert!(!a.c.seen.contains(&Seen::Done(hidden)));
}
