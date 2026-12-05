use std::io::Read;

use super::*;

fn holding(inbound: Vec<u8>) -> Bus {
    let (socket, _) = UnixStream::pair().unwrap();
    Bus {
        socket,
        inbound,
        outbound: Vec::new(),
        descriptors: VecDeque::new(),
        kept: VecDeque::new(),
        serial: 0,
    }
}

#[test]
fn accepts_a_message_read_but_not_taken_as_waiting_and_rejects_half_of_one() {
    let mut signal = Message::call("", "/a", "a.b", "C");
    (signal.kind, signal.serial) = (Kind::Signal, 1);
    let whole = signal.encode();
    assert!(holding(whole.clone()).waiting());
    for end in [0, 10, whole.len() - 1] {
        assert!(!holding(whole[..end].to_vec()).waiting(), "{end}");
    }
}

#[test]
fn rejects_a_message_whose_descriptors_did_not_come() {
    let mut signal = Message::call("", "/a", "a.b", "C").with("h", |w| w.descriptor(0));
    (signal.kind, signal.serial, signal.descriptors) = (Kind::Signal, 1, 1);
    let error = holding(signal.encode()).next().unwrap_err();
    assert!(
        error.to_string().contains("without its descriptors"),
        "{error}"
    );
}

#[test]
fn the_system_bus_is_where_the_address_says_or_in_its_usual_place() {
    let usual = PathBuf::from("/run/dbus/system_bus_socket");
    assert_eq!(system_socket(None), usual);
    assert_eq!(system_socket(Some("tcp:host=x")), usual);
    let named = system_socket(Some("unix:path=/a/b,guid=1;tcp:host=x"));
    assert_eq!(named, PathBuf::from("/a/b"));
}

#[test]
fn accepts_messages_a_full_socket_has_no_room_for_and_sends_them_whole_later() {
    let (socket, mut peer) = UnixStream::pair().unwrap();
    socket.set_nonblocking(true).unwrap();
    peer.set_nonblocking(true).unwrap();
    let mut bus = holding(Vec::new());
    bus.socket = socket;
    let call = Message::call("a.b", "/a", "a.b", "C").with("s", |w| w.string(&"x".repeat(1000)));
    let length = call.encode().len();
    let mut count = 0;
    while !bus.unsent() {
        bus.send(call.clone()).unwrap();
        count += 1;
    }
    let (mut read, mut room) = (0, [0; 4096]);
    while read < count * length {
        match peer.read(&mut room) {
            Ok(got) => read += got,
            Err(e) => assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}"),
        }
        bus.flush().unwrap();
    }
    assert!(!bus.unsent());
}

#[test]
fn rejects_more_for_a_bus_that_takes_nothing_in() {
    let (socket, _peer) = UnixStream::pair().unwrap();
    socket.set_nonblocking(true).unwrap();
    let mut bus = holding(Vec::new());
    bus.socket = socket;
    let call = Message::call("a.b", "/a", "a.b", "C").with("s", |w| w.string(&"x".repeat(1000)));
    // Far more than the socket and our own room hold.
    let refused = (0..10_000).find_map(|_| bus.send(call.clone()).err());
    assert!(refused.unwrap().to_string().contains("takes nothing"));
}
