//! The code generated from `protocols/`.

use std::collections::VecDeque;

use wire::codec::{Args, Error, NewId, Out};
use wire::proto::{
    Iface, wl_callback, wl_display, wl_output, wl_region, wl_registry, wl_shm, wl_surface,
    xdg_toplevel,
};

/// The header and body of the single message in `out`.
fn split(out: &Out) -> (u32, u16, &[u8]) {
    let word = |at: usize| u32::from_ne_bytes(out.bytes[at..at + 4].try_into().unwrap());
    assert_eq!((word(4) >> 16) as usize, out.bytes.len());
    (word(0), word(4) as u16, &out.bytes[8..])
}

#[test]
fn every_interface_in_protocols_is_generated() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../protocols");
    let mut found = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "xml") {
            continue;
        }
        let source = std::fs::read_to_string(path).unwrap();
        for tag in source.split("<interface name=\"").skip(1) {
            let name = tag.split('"').next().unwrap();
            let iface = Iface::from_name(name).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(iface.name(), name);
            assert!(iface.version() >= 1);
            found += 1;
        }
    }
    assert_eq!(found, Iface::ALL.len());
    assert_eq!(Iface::from_name("wl_nothing"), None);
}

#[test]
fn registry_bind_is_opcode_0_with_an_untyped_new_id() {
    let id = NewId {
        interface: "wl_compositor",
        version: 6,
        id: 3,
    };
    let mut out = Out::default();
    wl_registry::req::bind(&mut out, 2, 1, id).unwrap();
    let (object, opcode, body) = split(&out);
    assert_eq!((object, opcode), (2, 0));
    // name, string length + 14 bytes padded to 16, version, id
    assert_eq!(body.len(), 4 + 4 + 16 + 4 + 4);
    let mut fds = VecDeque::new();
    let parsed = wl_registry::Request::parse(opcode, &mut Args::new(body, &mut fds)).unwrap();
    assert!(matches!(parsed, wl_registry::Request::Bind { name: 1, id: got } if got == id));
}

#[test]
fn surface_attach_is_opcode_1_with_a_nullable_buffer() {
    for buffer in [Some(9), None] {
        let mut out = Out::default();
        wl_surface::req::attach(&mut out, 5, buffer, -1, 2).unwrap();
        let (object, opcode, body) = split(&out);
        assert_eq!((object, opcode, body.len()), (5, 1, 12));
        assert_eq!(body[..4], buffer.unwrap_or(0).to_ne_bytes());
        let mut fds = VecDeque::new();
        let parsed = wl_surface::Request::parse(opcode, &mut Args::new(body, &mut fds)).unwrap();
        assert!(!parsed.is_destructor());
        assert!(matches!(
            parsed,
            wl_surface::Request::Attach { buffer: b, x: -1, y: 2 } if b == buffer
        ));
    }
}

#[test]
fn destructors_are_marked_in_both_directions() {
    let mut fds = VecDeque::new();
    let destroy = wl_surface::Request::parse(0, &mut Args::new(&[], &mut fds)).unwrap();
    assert!(destroy.is_destructor());
    let body = 7_u32.to_ne_bytes();
    let done = wl_callback::Event::parse(0, &mut Args::new(&body, &mut fds)).unwrap();
    assert!(done.is_destructor());
}

#[test]
fn fds_travel_beside_the_bytes() {
    let fd: std::os::fd::OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
    let mut out = Out::default();
    wl_shm::req::create_pool(&mut out, 4, 8, fd, 4096).unwrap();
    let mut fds = std::mem::take(&mut out.fds);
    let (_, opcode, body) = split(&out);
    assert_eq!((opcode, body.len()), (0, 8));
    let parsed = wl_shm::Request::parse(opcode, &mut Args::new(body, &mut fds)).unwrap();
    assert!(matches!(
        parsed,
        wl_shm::Request::CreatePool {
            id: 8,
            size: 4096,
            ..
        }
    ));
    assert!(fds.is_empty());
}

#[test]
fn events_use_their_own_opcodes() {
    let mut out = Out::default();
    wl_display::ev::delete_id(&mut out, 1, 12).unwrap();
    assert_eq!((split(&out).0, split(&out).1), (1, 1));
}

#[test]
fn parse_rejects_unknown_opcodes_and_wrong_lengths() {
    let mut fds = VecDeque::new();
    let mut parse = |opcode, body: &[u8]| {
        wl_surface::Request::parse(opcode, &mut Args::new(body, &mut fds)).map(|_| ())
    };
    assert_eq!(parse(200, &[]), Err(Error::UnknownOpcode(200)));
    assert_eq!(parse(1, &[0; 8]), Err(Error::Truncated));
    assert_eq!(parse(1, &[0; 16]), Err(Error::TrailingBytes));
    // An interface without events knows no opcode at all.
    let none = wl_region::Event::parse(0, &mut Args::new(&[], &mut fds));
    assert_eq!(none.err(), Some(Error::UnknownOpcode(0)));
}

#[test]
fn signature_tables_carry_the_version_that_added_a_message() {
    let since = |name| {
        let found = wl_surface::REQUESTS.iter().find(|s| s.name == name);
        found.unwrap().since
    };
    assert_eq!((since("attach"), since("damage_buffer")), (1, 4));
}

#[test]
fn enum_entries_are_constants() {
    assert_eq!(wl_output::transform::_90, 1);
    assert_eq!(wl_display::error::INVALID_METHOD, 1);
    assert_eq!(wl_shm::format::XRGB8888, 1);
    assert_eq!(xdg_toplevel::state::ACTIVATED, 4);
    assert_eq!(wl_surface::NAME, "wl_surface");
}
