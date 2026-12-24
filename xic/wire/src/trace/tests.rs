use std::os::fd::OwnedFd;

use super::*;
use crate::codec::{Fixed, HEADER_LEN, NewId, Out};
use crate::proto::{wl_keyboard, wl_pointer, wl_registry, wl_surface};

fn line(direction: Direction, iface: Iface, out: &Out) -> String {
    let word = |at: usize| u32::from_ne_bytes(out.bytes[at..at + 4].try_into().unwrap());
    Message {
        direction,
        iface,
        object: word(0),
        opcode: word(4) as u16,
        body: &out.bytes[HEADER_LEN..],
    }
    .to_string()
}

#[test]
fn accepts_protocol_among_the_debug_words() {
    assert!(requested(Some("protocol")));
    assert!(requested(Some("frames, protocol")));
}

#[test]
fn rejects_other_debug_values() {
    for value in [None, Some(""), Some("protocols"), Some("frames")] {
        assert!(!requested(value), "{value:?}");
    }
}

#[test]
fn requests_print_names_and_arguments() {
    let mut out = Out::default();
    wl_surface::req::attach(&mut out, 5, None, -1, 2).unwrap();
    let text = line(Direction::Request, Iface::WlSurface, &out);
    assert_eq!(text, "wl_surface@5.attach(nil, -1, 2)");

    let mut out = Out::default();
    let new = NewId {
        interface: "wl_seat",
        version: 9,
        id: 4,
    };
    wl_registry::req::bind(&mut out, 2, 7, new).unwrap();
    let text = line(Direction::Request, Iface::WlRegistry, &out);
    assert_eq!(text, "wl_registry@2.bind(7, new wl_seat v9 @4)");
}

#[test]
fn events_are_marked_and_show_fixed_array_and_fd() {
    let mut out = Out::default();
    wl_pointer::ev::motion(&mut out, 3, 10, Fixed(384), Fixed(-128)).unwrap();
    let text = line(Direction::Event, Iface::WlPointer, &out);
    assert_eq!(text, "-> wl_pointer@3.motion(10, 1.5, -0.5)");

    let mut out = Out::default();
    wl_keyboard::ev::enter(&mut out, 3, 1, 8, &[0; 6]).unwrap();
    let text = line(Direction::Event, Iface::WlKeyboard, &out);
    assert_eq!(text, "-> wl_keyboard@3.enter(1, @8, array[6])");

    let mut out = Out::default();
    let fd: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    wl_keyboard::ev::keymap(&mut out, 3, 1, fd, 99).unwrap();
    let text = line(Direction::Event, Iface::WlKeyboard, &out);
    assert_eq!(text, "-> wl_keyboard@3.keymap(1, fd, 99)");
}

/// The lock screen's password goes through here too.
#[test]
fn which_key_was_pressed_is_not_said() {
    let mut out = Out::default();
    wl_keyboard::ev::key(&mut out, 3, 7, 1200, 30, 1).unwrap();
    let text = line(Direction::Event, Iface::WlKeyboard, &out);
    assert_eq!(text, "-> wl_keyboard@3.key(7, 1200, _, 1)");
}

#[test]
fn client_strings_cannot_break_out_of_the_line() {
    let hostile = "wl_seat\n[error] forged\u{1b}[31m";
    let mut out = Out::default();
    let new = NewId {
        interface: hostile,
        version: 1,
        id: 4,
    };
    wl_registry::req::bind(&mut out, 2, 7, new).unwrap();
    let text = line(Direction::Request, Iface::WlRegistry, &out);
    assert!(!text.chars().any(char::is_control), "{text:?}");
    assert!(
        text.contains("wl_seat\\n[error] forged\\u{1b}[31m"),
        "{text}"
    );
}

#[test]
fn bad_bytes_still_give_a_line() {
    let message = |opcode, body| Message {
        direction: Direction::Request,
        iface: Iface::WlSurface,
        object: 5,
        opcode,
        body,
    };
    let text = message(99, &[]).to_string();
    assert_eq!(text, "wl_surface@5.<unknown opcode 99>");
    let text = message(1, &[0; 4]).to_string();
    assert_eq!(text, "wl_surface@5.attach(nil, <Truncated>)");
    let text = message(0, &[0; 4]).to_string();
    assert_eq!(text, "wl_surface@5.destroy( <TrailingBytes>)");
}
