//! The fake host's own rules, each with a client that keeps to it and one
//! that doesn't. These are libwayland's: a host that is laxer would let xic
//! do what ends its session on a real one.

mod host;

use std::io::Write;
use std::os::unix::net::UnixStream;

use host::Host;
use host::strict::Violation;
use wire::codec::{Error, NewId, Out};
use wire::conn::{Conn, Fill};
use wire::proto::{wl_compositor, wl_display, wl_registry, wl_surface};

/// A client writing whatever a test says. Registry 2 and compositor 3.
struct Raw {
    host: Host,
    conn: Conn,
    /// For bytes the codec would not write.
    socket: UnixStream,
}

const REGISTRY: u32 = 2;
const COMPOSITOR: u32 = 3;
/// The fake host's first global is its compositor.
const COMPOSITOR_NAME: u32 = 1;

fn bound(version: u32) -> Raw {
    let (host, socket): (Host, UnixStream) = Host::bare();
    let kept = socket.try_clone().unwrap();
    let conn = Conn::new(socket, 1 << 16).unwrap();
    let mut raw = Raw {
        host,
        conn,
        socket: kept,
    };
    raw.send(|out| wl_display::req::get_registry(out, 1, REGISTRY));
    let new = NewId {
        interface: "wl_compositor",
        version,
        id: COMPOSITOR,
    };
    raw.send(|out| wl_registry::req::bind(out, REGISTRY, COMPOSITOR_NAME, new));
    raw
}

impl Raw {
    fn send(&mut self, write: impl FnOnce(&mut Out) -> Result<(), Error>) {
        self.conn.send(write).unwrap();
        self.conn.flush().unwrap();
        self.host.serve();
    }

    fn surface(&mut self, id: u32) {
        self.send(|out| wl_compositor::req::create_surface(out, COMPOSITOR, id));
    }

    fn destroy(&mut self, surface: u32) {
        self.send(|out| wl_surface::req::destroy(out, surface));
    }

    /// Time for what the host queued to be sent, and known to have arrived.
    fn settle(&mut self) {
        self.host.serve();
        self.host.serve();
    }

    fn broke(&self) -> Option<&Violation> {
        self.host.rules.broke.as_ref()
    }

    fn refused(&self, why: &str) {
        let broke = self.broke().expect("refused");
        assert!(broke.why.contains(why), "{broke:?}");
    }
}

#[test]
fn accepts_new_ids_in_order_and_rejects_a_gap() {
    let mut raw = bound(6);
    raw.surface(4);
    raw.surface(5);
    assert_eq!(raw.broke(), None);
    raw.surface(7);
    raw.refused("new id 7 skips");
}

/// What nested xic did before its fix: it took the id for a buffer before the
/// one for its params, and asked for the params first.
#[test]
fn rejects_two_ids_asked_for_in_the_wrong_order() {
    let mut raw = bound(6);
    let (buffer, params) = (4, 5);
    raw.send(|out| {
        wl_compositor::req::create_surface(out, COMPOSITOR, params)?;
        wl_compositor::req::create_surface(out, COMPOSITOR, buffer)
    });
    raw.refused("new id 5 skips");
}

#[test]
fn rejects_an_id_in_use() {
    let mut raw = bound(6);
    raw.surface(4);
    raw.surface(4);
    raw.refused("is in use");
}

/// Surfaces 4 and 5, then both destroyed, 5 last, and the client told.
fn two_freed() -> Raw {
    let mut raw = bound(6);
    raw.surface(4);
    raw.surface(5);
    raw.destroy(4);
    raw.destroy(5);
    raw.settle();
    raw
}

#[test]
fn accepts_the_id_freed_last_first_then_the_one_before_it_then_a_new_one() {
    let mut raw = two_freed();
    raw.surface(5);
    raw.surface(4);
    raw.surface(6);
    assert_eq!(raw.broke(), None);
}

#[test]
fn rejects_reusing_an_older_freed_id_or_taking_a_new_one_instead() {
    let mut raw = two_freed();
    raw.surface(4);
    raw.refused("out of order");
    let mut raw = two_freed();
    raw.surface(6);
    raw.refused("although a freed id waits");
}

#[test]
fn rejects_reusing_an_id_before_its_delete_id_went_out() {
    let mut raw = bound(6);
    raw.surface(4);
    // Both in one write: the host has said nothing in between.
    raw.send(|out| {
        wl_surface::req::destroy(out, 4)?;
        wl_compositor::req::create_surface(out, COMPOSITOR, 4)
    });
    raw.refused("before its delete_id");
}

#[test]
fn accepts_a_request_its_objects_version_has_and_rejects_a_later_one() {
    // set_buffer_scale arrived in version 3, which a surface inherits.
    let scale = |version| {
        let mut raw = bound(version);
        raw.surface(4);
        raw.send(|out| wl_surface::req::set_buffer_scale(out, 4, 1));
        raw
    };
    assert_eq!(scale(3).broke(), None);
    scale(2).refused("needs version 3");
}

#[test]
fn rejects_binding_a_version_the_global_does_not_have() {
    bound(7).refused("cannot bind wl_compositor 7");
}

/// A message by hand: object, opcode and words.
fn by_hand(raw: &mut Raw, object: u32, opcode: u16, words: &[u32]) {
    let size = 8 + 4 * words.len() as u32;
    let mut bytes = Vec::new();
    for word in [object, size << 16 | u32::from(opcode)].iter().chain(words) {
        bytes.extend_from_slice(&word.to_ne_bytes());
    }
    raw.socket.write_all(&bytes).unwrap();
    raw.host.serve();
}

#[test]
fn accepts_a_known_request_and_rejects_an_unknown_one_or_object() {
    let mut raw = bound(6);
    raw.surface(4);
    // wl_surface.commit.
    by_hand(&mut raw, 4, 6, &[]);
    assert_eq!(raw.broke(), None);
    by_hand(&mut raw, 4, 99, &[]);
    raw.refused("wl_surface has no request 99");
    let mut raw = bound(6);
    by_hand(&mut raw, 9, 0, &[]);
    raw.refused("invalid object 9");
}

#[test]
fn accepts_arguments_that_fit_and_rejects_short_long_or_naming_nothing() {
    // wl_surface.attach: buffer, x, y.
    let attach = |words: &[u32]| {
        let mut raw = bound(6);
        raw.surface(4);
        by_hand(&mut raw, 4, 1, words);
        raw
    };
    assert_eq!(attach(&[0, 0, 0]).broke(), None);
    attach(&[0, 0]).refused("too short");
    attach(&[0, 0, 0, 0]).refused("too long");
    attach(&[40, 0, 0]).refused("names no object 40");
}

#[test]
fn a_client_that_broke_a_rule_is_told_and_disconnected() {
    let mut raw = bound(6);
    raw.surface(7);
    let code = wl_display::error::INVALID_OBJECT;
    let mut told = None;
    loop {
        let filled = raw.conn.fill().unwrap();
        while let Some(mut message) = raw.conn.next_message().unwrap() {
            if message.object == 1 && message.opcode == 0 {
                let event = wl_display::Event::parse(0, &mut message.args).unwrap();
                if let wl_display::Event::Error { code, .. } = event {
                    told = Some(code);
                }
            }
        }
        match filled {
            Fill::Closed => break,
            Fill::WouldBlock => panic!("still connected"),
            Fill::Read | Fill::Full => {}
        }
    }
    assert_eq!(told, Some(code));
}
