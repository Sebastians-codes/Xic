//! Nested xic shares the clipboard with its host and passes cursors on.

mod client;
mod host;

use std::io::{Read, Write};

use client::{Seen, Shell, TestClient};
use host::Host;
use wire::proto::{wl_data_device, wl_data_offer, wl_pointer, wp_cursor_shape_device_v1};
use xic::desktop::Options;
use xic::event_loop::EventLoop;

struct Nested {
    host: Host,
    server: EventLoop,
    c: TestClient,
    s: Shell,
    manager: u32,
    device: u32,
    pointer: u32,
}

/// Both sides, until quiet.
fn pump(n: &mut Nested) {
    for _ in 0..3 {
        n.c.pump(&mut n.server);
        n.host.pump(&mut n.server);
    }
}

/// A client with a window in nested xic.
fn nested() -> Nested {
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((400, 300), options);
    host.pump(&mut server);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let [manager, device] = c.clipboard(s);
    c.keyboard(s);
    let pointer = c.pointer(s);
    c.open_window(&mut server, s);
    let mut n = Nested {
        host,
        server,
        c,
        s,
        manager,
        device,
        pointer,
    };
    n.host.enter_pointer();
    n.host.key(30);
    // After the key: what was typed hides the pointer until the mouse stirs.
    n.host.motion(5, 5);
    pump(&mut n);
    n
}

fn through(from: std::os::fd::OwnedFd, mut reader: std::io::PipeReader) -> String {
    let mut into = std::fs::File::from(from);
    into.write_all(b"text").unwrap();
    drop(into);
    let mut got = String::new();
    reader.read_to_string(&mut got).unwrap();
    got
}

#[test]
fn what_the_host_copies_a_client_pastes_from_the_host_itself() {
    let mut n = nested();
    n.host.copy("text/plain");
    pump(&mut n);
    let offer = n.c.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => *offer,
        _ => None,
    });
    let offer = offer.expect("the host's selection");
    let (reader, writer) = std::io::pipe().unwrap();
    n.c.send(|out| wl_data_offer::req::receive(out, offer, "text/plain", writer.into()));
    pump(&mut n);
    let (kind, fd) = n.host.sharing.receives.remove(0);
    assert_eq!(kind, "text/plain");
    assert_eq!(through(fd, reader), "text");
}

#[test]
fn what_a_client_copies_the_host_can_paste() {
    let mut n = nested();
    let source = n.c.source(n.manager, &["text/plain"]);
    let (device, serial) = (n.device, n.c.serial);
    n.c.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
    pump(&mut n);
    assert_eq!(n.host.sharing.selected, Some(n.host.sharing.source));
    assert_eq!(n.host.sharing.types, ["text/plain"]);
    let (reader, writer) = std::io::pipe().unwrap();
    n.host.paste("text/plain", writer.into());
    pump(&mut n);
    let asked = Seen::Send {
        source,
        kind: "text/plain".into(),
    };
    assert!(n.c.seen.contains(&asked), "{:?}", n.c.seen);
    assert_eq!(through(n.c.fds.remove(0), reader), "text");
}

#[test]
fn a_client_cursor_is_passed_to_the_host_as_a_shape_or_a_surface() {
    let mut n = nested();
    let shapes = n.c.shape_device(n.pointer);
    let text = wp_cursor_shape_device_v1::shape::TEXT;
    n.c.set_shape(shapes, n.c.pointer_serial, text);
    pump(&mut n);
    assert_eq!(n.host.seen.cursor_shape, Some(text));
    let (cursor, _) = n.c.window(n.s.graphics);
    let (pointer, serial) = (n.pointer, n.c.pointer_serial);
    n.c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, Some(cursor), 1, 2));
    pump(&mut n);
    let shown = n.host.sharing.cursor.expect("a cursor");
    assert!(shown.0.is_some());
    assert_eq!((shown.1, shown.2), (1, 2));
    n.c.send(|out| wl_pointer::req::set_cursor(out, pointer, serial, None, 0, 0));
    pump(&mut n);
    assert_eq!(n.host.sharing.cursor, Some((None, 0, 0)));
}

#[test]
fn the_host_is_told_with_the_serial_of_the_keyboard_it_gave_us() {
    let mut n = nested();
    n.host.enter_keyboard(42);
    pump(&mut n);
    let source = n.c.source(n.manager, &["text/plain"]);
    let (device, serial) = (n.device, n.c.serial);
    n.c.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
    pump(&mut n);
    assert_eq!(n.host.sharing.serial, 42);
}

#[test]
fn a_source_given_up_is_destroyed_once_though_the_host_cancels_it_too() {
    let mut n = nested();
    let source = n.c.source(n.manager, &["text/plain"]);
    let (device, serial) = (n.device, n.c.serial);
    n.c.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
    pump(&mut n);
    let ours = n.host.sharing.source;
    n.c.send(|out| wl_data_device::req::set_selection(out, device, None, serial));
    n.c.pump(&mut n.server);
    // Its cancel was on the way before the host read of the destroy.
    n.host.cancel(ours);
    pump(&mut n);
    assert_eq!(n.host.sharing.destroyed, [ours]);
    assert!(!n.host.gone, "xic left");
}
