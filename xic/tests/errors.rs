//! A misbehaving client gets a protocol error and is disconnected; the others
//! are not disturbed.

mod client;

use std::io::Write;
use std::os::unix::net::UnixStream;

use client::{Scenario, TestClient, settle};
use wire::codec::Out;
use wire::proto::wl_display::{self, error};
use xic::event_loop::EventLoop;
use xic::server::Settings;

/// Client "a" misbehaves; client "b", connected before it, carries on.
fn offends(code: u32, offence: impl FnOnce(&mut TestClient)) {
    let scenario = Scenario::new()
        .client("b")
        .client("a")
        .run(offence)
        .expect_error(code)
        .client("b")
        .expect_alive();
    assert_eq!(scenario.connected(), 1);
}

/// Sends one hand-made message.
fn raw(client: &mut TestClient, object: u32, opcode: u16, words: &[u32]) {
    client.send(|out| {
        out.message(object, opcode, |body| {
            words.iter().try_for_each(|&word| body.uint(word))
        })
    });
}

#[test]
fn a_request_to_no_object() {
    offends(error::INVALID_OBJECT, |c| raw(c, 99, 0, &[]));
}

#[test]
fn an_unknown_opcode() {
    offends(error::INVALID_METHOD, |c| raw(c, 1, 7, &[]));
}

#[test]
fn a_request_to_an_object_already_destroyed() {
    offends(error::INVALID_OBJECT, |c| {
        // Both in one packet: the callback is gone before the second runs.
        let callback = c.sync();
        raw(c, callback, 0, &[]);
    });
}

#[test]
fn missing_and_surplus_arguments() {
    offends(error::INVALID_METHOD, |c| raw(c, 1, 0, &[]));
    offends(error::INVALID_METHOD, |c| raw(c, 1, 0, &[3, 4]));
}

#[test]
fn new_ids_that_are_null_used_or_skip_ahead() {
    offends(error::INVALID_METHOD, |c| raw(c, 1, 0, &[0]));
    offends(error::INVALID_OBJECT, |c| raw(c, 1, 0, &[1]));
    offends(error::INVALID_OBJECT, |c| raw(c, 1, 0, &[500]));
    offends(error::INVALID_OBJECT, |c| {
        let registry = c.registry;
        c.send(|out| wl_display::req::get_registry(out, 1, registry));
    });
}

/// A server with one well-behaved client, and a bare socket beside it.
fn beside_a_steady_client() -> (EventLoop, TestClient, UnixStream) {
    let mut server = EventLoop::headless(Settings::default());
    let steady = TestClient::connect(&mut server);
    let (peer, theirs) = UnixStream::pair().unwrap();
    server.connect(theirs).unwrap();
    (server, steady, peer)
}

#[test]
fn an_impossible_message_size() {
    let (mut server, mut steady, mut peer) = beside_a_steady_client();
    peer.write_all(&[1, 0, 0, 0, 0, 0, 3, 0]).unwrap();
    settle(&mut server);
    assert_eq!(server.server().clients().count(), 1);
    steady.roundtrip(&mut server);
}

/// Streams of plausible and implausible requests, some cut off mid-message.
#[test]
fn random_requests_never_disturb_the_server() {
    let mut seed = 0x1234_5678_9abc_def1_u64;
    let mut below = move |bound: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound) as u32
    };
    let (mut server, mut steady, first) = beside_a_steady_client();
    drop(first);
    for _ in 0..500 {
        let (mut peer, theirs) = UnixStream::pair().unwrap();
        server.connect(theirs).unwrap();
        let mut stream = Out::default();
        for _ in 0..1 + below(6) {
            let words: Vec<u32> = (0..below(6)).map(|_| below(8)).collect();
            let sent = stream.message(below(6), below(4) as u16, |body| {
                words.iter().try_for_each(|&word| body.uint(word))
            });
            sent.unwrap();
        }
        let cut = stream.bytes.len() - below(2) as usize * below(8) as usize;
        peer.write_all(&stream.bytes[..cut]).unwrap();
        settle(&mut server);
        drop(peer);
        settle(&mut server);
        assert_eq!(server.server().clients().count(), 1);
    }
    steady.roundtrip(&mut server);
}
