//! Messages byte for byte, and whatever bytes come back without a panic.

use dbus::message::{self, Kind, Message};
use dbus::{Malformed, Reader};

/// `Hello`, the first call on every connection, as the specification lays it
/// out.
#[test]
fn a_call_is_laid_out_as_the_specification_says() {
    let hello = Message {
        serial: 1,
        ..Message::call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
        )
    };
    let mut wanted = vec![b'l', 1, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 110, 0, 0, 0];
    // Each field: its number, a signature, then the value, from 8 bytes on.
    wanted.extend_from_slice(b"\x01\x01o\0\x15\0\0\0/org/freedesktop/DBus\0\0\0");
    wanted.extend_from_slice(b"\x06\x01s\0\x14\0\0\0org.freedesktop.DBus\0\0\0\0");
    wanted.extend_from_slice(b"\x02\x01s\0\x14\0\0\0org.freedesktop.DBus\0\0\0\0");
    wanted.extend_from_slice(b"\x03\x01s\0\x05\0\0\0Hello\0\0\0");
    assert_eq!(hello.encode(), wanted);
    assert_eq!(message::parse(&wanted), Ok(hello));
}

fn full() -> Message {
    let call = Message::call("a.b", "/a/b", "a.b.C", "Do").with("uusbha{sv}(yv)", |w| {
        w.uint(226);
        w.uint(1);
        w.string("pause");
        w.boolean(true);
        w.descriptor(0);
        w.array(8, |w| {
            w.structure(|w| {
                w.string("Active");
                w.variant("b", |w| w.boolean(false));
            });
        });
        w.structure(|w| {
            w.byte(7);
            w.variant("o", |w| w.string("/x"));
        });
    });
    Message {
        serial: 9,
        descriptors: 1,
        ..call
    }
}

#[test]
fn what_is_written_reads_back_value_for_value() {
    let sent = full();
    let bytes = sent.encode();
    assert_eq!(message::length(&bytes), Ok(Some(bytes.len())));
    let got = message::parse(&bytes).unwrap();
    assert_eq!(got, sent);
    let mut a = got.arguments();
    assert_eq!((a.uint(), a.uint()), (Ok(226), Ok(1)));
    assert_eq!(a.string(), Ok("pause"));
    assert_eq!(a.boolean(), Ok(true));
    assert_eq!(a.uint(), Ok(0), "the descriptor's index");
    let mut entries = a.array(b'{').unwrap();
    entries.pad(8).unwrap();
    assert_eq!(entries.string(), Ok("Active"));
    assert_eq!(entries.variant(), Ok("b"));
    assert_eq!(entries.boolean(), Ok(false));
    assert!(entries.is_empty());
    a.pad(8).unwrap();
    assert_eq!(a.byte(), Ok(7));
    assert_eq!(a.variant(), Ok("o"));
    assert_eq!(a.string(), Ok("/x"));
    assert!(a.is_empty());
}

#[test]
fn rejects_what_lacks_a_field_or_disagrees_with_its_signature() {
    let refused = |change: fn(&mut Message)| {
        let mut bad = full();
        change(&mut bad);
        message::parse(&bad.encode()).is_err()
    };
    assert!(refused(|m| m.member.clear()));
    assert!(refused(|m| m.serial = 0));
    assert!(refused(|m| m.signature = "uu".into()));
    assert!(refused(|m| m.signature = "uusbha{sv}(yv)u".into()));
    assert!(refused(|m| m.kind = Kind::Return));
    assert!(refused(|m| m.body.truncate(5)));
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound.max(1) as u64) as usize
    }
}

/// Reads whatever is there, as a client of the bus would.
fn taken(bytes: &[u8]) -> Result<(), Malformed> {
    let Some(length) = message::length(bytes)? else {
        return Ok(());
    };
    let Some(one) = bytes.get(..length) else {
        return Ok(());
    };
    message::parse(one).map(drop)
}

#[test]
fn damaged_and_random_bytes_never_panic() {
    let good = full().encode();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let (mut accepted, mut rejected) = (0, 0);
    for _ in 0..20_000 {
        let mut bad = good.clone();
        for _ in 0..1 + random.below(6) {
            let at = random.below(bad.len());
            bad[at] ^= 1 << random.below(8);
        }
        bad.truncate(1 + random.below(bad.len() + 20));
        match taken(&bad) {
            Ok(()) => accepted += 1,
            Err(_) => rejected += 1,
        }
    }
    assert!(accepted > 0 && rejected > 0, "{accepted} {rejected}");
    for _ in 0..5_000 {
        let bytes: Vec<u8> = (0..random.below(200))
            .map(|_| random.below(256) as u8)
            .collect();
        let _ = taken(&bytes);
        let mut reader = Reader::new(&bytes, random.below(2) == 0);
        let signature = ["a{sv}", "aaay", "(sa(yv))", "v", "aas"][random.below(5)];
        let _ = reader.skip(signature);
    }
}
