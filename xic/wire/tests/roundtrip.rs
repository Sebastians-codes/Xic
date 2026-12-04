//! Every argument kind written by a generated writer and read back.

use std::collections::VecDeque;
use std::os::fd::{AsRawFd, OwnedFd};

use wire::codec::{Args, Fixed, HEADER_LEN, NewId, Out};
use wire::proto::{wl_compositor, wl_data_offer, wl_keyboard, wl_pointer, wl_registry, wl_surface};

fn body(out: &Out) -> &[u8] {
    &out.bytes[HEADER_LEN..]
}

macro_rules! read_back {
    ($parse:path, $out:expr, $fds:ident) => {{
        let opcode = u32::from_ne_bytes($out.bytes[4..8].try_into().unwrap()) as u16;
        $parse(opcode, &mut Args::new(body(&$out), &mut $fds)).unwrap()
    }};
}

#[test]
fn int_and_nullable_object() {
    for (buffer, x, y) in [(Some(u32::MAX), i32::MIN, i32::MAX), (None, 0, -1)] {
        let mut out = Out::default();
        let mut fds = VecDeque::new();
        wl_surface::req::attach(&mut out, 1, buffer, x, y).unwrap();
        let got = read_back!(wl_surface::Request::parse, out, fds);
        assert!(matches!(
            got,
            wl_surface::Request::Attach { buffer: b, x: gx, y: gy }
                if (b, gx, gy) == (buffer, x, y)
        ));
    }
}

#[test]
fn uint_and_fixed() {
    let mut out = Out::default();
    let mut fds = VecDeque::new();
    wl_pointer::ev::motion(&mut out, 1, u32::MAX, Fixed(i32::MIN), Fixed(257)).unwrap();
    let got = read_back!(wl_pointer::Event::parse, out, fds);
    assert!(matches!(
        got,
        wl_pointer::Event::Motion {
            time: u32::MAX,
            surface_x: Fixed(i32::MIN),
            surface_y: Fixed(257)
        }
    ));
}

#[test]
fn nullable_string() {
    // Every padding length, the empty string and null.
    for mime in [
        None,
        Some(""),
        Some("a"),
        Some("ab"),
        Some("abc"),
        Some("text/é"),
    ] {
        let mut out = Out::default();
        let mut fds = VecDeque::new();
        wl_data_offer::req::accept(&mut out, 1, 5, mime).unwrap();
        assert_eq!(out.bytes.len() % 4, 0);
        let got = read_back!(wl_data_offer::Request::parse, out, fds);
        assert!(matches!(
            got,
            wl_data_offer::Request::Accept { serial: 5, mime_type } if mime_type == mime
        ));
    }
}

#[test]
fn array() {
    for length in 0..9 {
        let keys: Vec<u8> = (1..=length).collect();
        let mut out = Out::default();
        let mut fds = VecDeque::new();
        wl_keyboard::ev::enter(&mut out, 1, 2, 3, &keys).unwrap();
        let got = read_back!(wl_keyboard::Event::parse, out, fds);
        assert!(matches!(
            got,
            wl_keyboard::Event::Enter { serial: 2, surface: 3, keys: k } if k == keys
        ));
    }
}

#[test]
fn new_ids_with_and_without_an_interface() {
    let mut out = Out::default();
    let mut fds = VecDeque::new();
    wl_compositor::req::create_surface(&mut out, 1, 9).unwrap();
    let got = read_back!(wl_compositor::Request::parse, out, fds);
    assert!(matches!(
        got,
        wl_compositor::Request::CreateSurface { id: 9 }
    ));

    let new = NewId {
        interface: "wl_output",
        version: 4,
        id: 12,
    };
    let mut out = Out::default();
    wl_registry::req::bind(&mut out, 2, 3, new).unwrap();
    let got = read_back!(wl_registry::Request::parse, out, fds);
    assert!(matches!(got, wl_registry::Request::Bind { name: 3, id } if id == new));
}

#[test]
fn descriptor() {
    let fd: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    let raw = fd.as_raw_fd();
    let mut out = Out::default();
    wl_keyboard::ev::keymap(&mut out, 1, 1, fd, 77).unwrap();
    let mut fds = std::mem::take(&mut out.fds);
    let got = read_back!(wl_keyboard::Event::parse, out, fds);
    assert!(matches!(
        got,
        wl_keyboard::Event::Keymap { format: 1, fd, size: 77 } if fd.as_raw_fd() == raw
    ));
}
