//! A drag's icon: drawn at the pointer over everything while the drag lasts,
//! and never in the way of it.

mod client;

use std::os::unix::fs::FileExt;

use client::{Graphics, Scenario, Seen, Shell, TestClient, pool_file};
use wire::proto::wl_shm::format;
use wire::proto::{wl_data_device, wl_data_source, wl_surface};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

const LEFT_BUTTON: u32 = 0x110;
const ICON: u32 = 0x12_ab34;
/// The first window's surface covers this point; the second's, that.
const FIRST: (i32, i32) = (5, 5);
const SECOND: (i32, i32) = (1283, 5);

/// A buffer of `side` squared pixels of one colour.
fn square(c: &mut TestClient, g: Graphics, side: i32, colour: u32) -> u32 {
    let bytes: Vec<u8> = (0..side * side)
        .flat_map(|_| colour.to_ne_bytes())
        .collect();
    let fd = pool_file(bytes.len() as u64);
    let file = std::fs::File::from(fd.try_clone().unwrap());
    file.write_all_at(&bytes, 0).unwrap();
    let pool = c.pool(g, fd, bytes.len() as i32);
    c.buffer_in(pool, [0, side, side, side * 4], format::XRGB8888)
}

#[derive(Clone, Copy)]
struct Dragger {
    s: Shell,
    manager: u32,
    device: u32,
    window: u32,
}

fn open(server: &mut EventLoop, c: &mut TestClient) -> Dragger {
    let s = c.shell();
    c.roundtrip(server);
    let [manager, device] = c.clipboard(s);
    c.pointer(s);
    let window = c.open_window(server, s).surface;
    Dragger {
        s,
        manager,
        device,
        window,
    }
}

fn pointer(s: Scenario, (x, y): (i32, i32)) -> Scenario {
    s.input(Input::Backend(Event::Pointer { x, y }))
}

fn button(s: Scenario, pressed: bool) -> Scenario {
    let code = LEFT_BUTTON;
    s.input(Input::Backend(Event::Button { code, pressed }))
}

fn pixel(s: &mut Scenario, (x, y): (i32, i32)) -> u32 {
    let (size, pixels) = s.server.picture();
    pixels[(y * size.w + x) as usize] & 0x00ff_ffff
}

/// Two windows side by side, the second client's on the right; the first
/// presses on its own.
fn pressed() -> (Scenario, Dragger) {
    let size = layout::Size { w: 2560, h: 1600 };
    let screen = Input::Backend(Event::Resized(size));
    let mut s = Scenario::new().input(screen).client("first");
    let first = s.make(open);
    let mut s = s.client("second");
    s.make(open);
    let s = button(pointer(s.client("first"), FIRST), true);
    (s, first)
}

/// Starts a drag with a two by two icon, held by its middle, and returns the
/// icon's surface and the source.
fn drag(s: &mut Scenario, d: Dragger, serial: Option<u32>) -> (u32, u32) {
    s.make(|server, c| {
        let icon = c.surface(d.s.graphics);
        let source = c.drag_source(d.manager, "text/plain");
        let serial = serial.unwrap_or(c.pointer_serial);
        c.send(|out| {
            wl_data_device::req::start_drag(
                out,
                d.device,
                Some(source),
                d.window,
                Some(icon),
                serial,
            )
        });
        let held = square(c, d.s.graphics, 2, ICON);
        c.send(|out| wl_surface::req::offset(out, icon, -1, -1));
        c.attach(icon, Some(held));
        c.commit(icon);
        c.roundtrip(server);
        (icon, source)
    })
}

#[test]
fn accepts_a_drags_icon_by_drawing_it_at_the_pointer_until_the_drop() {
    let (mut s, first) = pressed();
    let before = pixel(&mut s, (600, 600));
    drag(&mut s, first, None);
    // Over its own window, moved from the pointer as it asked.
    assert_eq!(pixel(&mut s, (FIRST.0 - 1, FIRST.1 - 1)), ICON);
    assert_eq!(pixel(&mut s, FIRST), ICON);
    assert_ne!(pixel(&mut s, (FIRST.0 + 1, FIRST.1)), ICON);
    let mut s = pointer(s, (600, 600));
    assert_eq!(pixel(&mut s, (600, 600)), ICON, "over the background");
    assert_ne!(pixel(&mut s, FIRST), ICON, "gone from where it was");
    let mut s = button(s, false);
    assert!(!s.server.server().dragging());
    assert_eq!(pixel(&mut s, (600, 600)), before);
}

#[test]
fn the_icon_lies_over_the_window_the_drag_is_on_and_is_not_in_its_way() {
    let (mut s, first) = pressed();
    drag(&mut s, first, None);
    let mut s = pointer(s.client("second"), SECOND);
    assert_eq!(pixel(&mut s, SECOND), ICON);
    s.check(|c| {
        let entered = |e: &Seen| matches!(e, Seen::DragEnter { .. });
        assert!(c.seen.iter().any(entered), "{:?}", c.seen);
    });
}

#[test]
fn the_icon_gets_its_frames_while_dragged_and_leaves_with_its_source() {
    let (mut s, first) = pressed();
    let (icon, source) = drag(&mut s, first, None);
    let frame = s.make(|server, c| {
        let frame = c.frame(icon);
        c.commit(icon);
        c.pump(server);
        server.frame();
        server.frame();
        c.roundtrip(server);
        frame
    });
    s = s.check(|c| assert!(c.seen.contains(&Seen::Done(frame)), "{:?}", c.seen));
    let mut s = s.run(|c| c.send(|out| wl_data_source::req::destroy(out, source)));
    assert!(!s.server.server().dragging());
    assert_ne!(pixel(&mut s, FIRST), ICON);
}

#[test]
fn rejects_drawing_the_icon_of_a_drag_that_was_refused() {
    let (mut s, first) = pressed();
    let (_, source) = drag(&mut s, first, Some(0));
    assert!(!s.server.server().dragging());
    assert_ne!(pixel(&mut s, FIRST), ICON);
    s.check(|c| assert!(c.seen.contains(&Seen::Cancelled(source)), "{:?}", c.seen));
}
