//! Copy and paste between xic's own clients.

mod client;

use std::io::{Read, Write};

use client::{Scenario, Seen, Shell, TestClient, screen};
use wire::proto::{wl_data_device, wl_data_offer, wl_display};
use xic::event_loop::EventLoop;
use xic::server::MOST_TYPES;

fn connect(server: &mut EventLoop) -> (TestClient, Shell, [u32; 2]) {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let clipboard = c.clipboard(s);
    // Its serials are what a selection is set with.
    c.keyboard(s);
    c.roundtrip(server);
    (c, s, clipboard)
}

/// Sets the selection with the serial of the client's latest key event.
fn set(c: &mut TestClient, device: u32, source: Option<u32>) {
    let serial = c.serial;
    c.send(|out| wl_data_device::req::set_selection(out, device, source, serial));
}

fn selected(c: &TestClient) -> Option<u32> {
    c.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => Some(*offer),
        _ => None,
    })?
}

#[test]
fn what_one_client_copies_another_pastes() {
    let mut server = screen();
    let (mut a, shell_a, [manager, device]) = connect(&mut server);
    a.open_window(&mut server, shell_a);
    let source = a.source(manager, &["text/plain"]);
    set(&mut a, device, Some(source));
    a.roundtrip(&mut server);
    // The next window takes focus and is offered the selection.
    let (mut b, shell_b, _) = connect(&mut server);
    b.open_window(&mut server, shell_b);
    b.roundtrip(&mut server);
    let offer = selected(&b).expect("a selection");
    let kind = "text/plain".to_owned();
    assert!(b.seen.contains(&Seen::Offered { offer, kind }));
    let (mut reader, writer) = std::io::pipe().unwrap();
    b.send(|out| wl_data_offer::req::receive(out, offer, "text/plain", writer.into()));
    b.pump(&mut server);
    a.roundtrip(&mut server);
    let asked = Seen::Send {
        source,
        kind: "text/plain".into(),
    };
    assert!(a.seen.contains(&asked), "{:?}", a.seen);
    let mut into = std::fs::File::from(a.fds.remove(0));
    into.write_all(b"copied").unwrap();
    drop(into);
    let mut pasted = String::new();
    reader.read_to_string(&mut pasted).unwrap();
    assert_eq!(pasted, "copied");
}

#[test]
fn a_new_selection_cancels_the_old_source() {
    let mut server = screen();
    let (mut a, shell, [manager, device]) = connect(&mut server);
    a.open_window(&mut server, shell);
    let first = a.source(manager, &["a"]);
    a.roundtrip(&mut server);
    set(&mut a, device, Some(first));
    let second = a.source(manager, &["b"]);
    set(&mut a, device, Some(second));
    a.roundtrip(&mut server);
    assert!(a.seen.contains(&Seen::Cancelled(first)));
    assert!(!a.seen.contains(&Seen::Cancelled(second)));
    set(&mut a, device, None);
    a.roundtrip(&mut server);
    assert_eq!(selected(&a), None);
}

fn offering(count: usize) -> Scenario {
    Scenario::new().client("a").run(|c| {
        let s = c.shell();
        let [manager, _] = c.clipboard(s);
        let types = vec!["t"; count];
        c.source(manager, &types);
    })
}

#[test]
fn a_source_offers_only_so_many_types() {
    offering(MOST_TYPES).expect_alive();
    offering(MOST_TYPES + 1).expect_error(wl_display::error::NO_MEMORY);
}

#[test]
fn a_client_in_the_background_cannot_take_the_clipboard() {
    let mut server = screen();
    let (mut thief, thief_shell, [thief_manager, thief_device]) = connect(&mut server);
    thief.open_window(&mut server, thief_shell);
    thief.roundtrip(&mut server);
    // It had the focus once, and a serial from then.
    let (mut owner, shell, [manager, device]) = connect(&mut server);
    owner.open_window(&mut server, shell);
    let copied = owner.source(manager, &["text/plain"]);
    owner.roundtrip(&mut server);
    set(&mut owner, device, Some(copied));
    owner.roundtrip(&mut server);
    let swapped = thief.source(thief_manager, &["text/plain"]);
    set(&mut thief, thief_device, Some(swapped));
    thief.roundtrip(&mut server);
    owner.roundtrip(&mut server);
    assert!(thief.seen.contains(&Seen::Cancelled(swapped)));
    assert!(!owner.seen.contains(&Seen::Cancelled(copied)));
}

#[test]
fn the_focused_client_needs_a_serial_it_was_sent() {
    let mut server = screen();
    let (mut c, shell, [manager, device]) = connect(&mut server);
    c.open_window(&mut server, shell);
    let source = c.source(manager, &["a"]);
    c.send(|out| wl_data_device::req::set_selection(out, device, Some(source), 0xdead_beef));
    c.roundtrip(&mut server);
    assert!(c.seen.contains(&Seen::Cancelled(source)));
    assert_eq!(selected(&c), None);
}
