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
    c.roundtrip(server);
    (c, s, clipboard)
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
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(source), 0));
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
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(first), 0));
    let second = a.source(manager, &["b"]);
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(second), 0));
    a.roundtrip(&mut server);
    assert!(a.seen.contains(&Seen::Cancelled(first)));
    assert!(!a.seen.contains(&Seen::Cancelled(second)));
    a.send(|out| wl_data_device::req::set_selection(out, device, None, 0));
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
