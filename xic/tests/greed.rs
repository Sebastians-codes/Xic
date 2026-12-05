//! A client that asks for too much ends at most itself: not the others, and
//! not by using up what the server has for all of them.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;

use client::{Seen, Shell, TestClient, pool_file, screen};
use sharing::{TILED, sharing};
use wire::proto::{wl_data_device, wl_data_offer};
use xic::event_loop::EventLoop;
use xic::surface::dmabuf::{ARGB, MAX_PLANES_HELD};

fn connect(server: &mut EventLoop) -> (TestClient, Shell, [u32; 2]) {
    let mut c = TestClient::connect(server);
    c.get_registry();
    c.roundtrip(server);
    let s = c.shell();
    let clipboard = c.clipboard(s);
    c.keyboard(s);
    c.roundtrip(server);
    (c, s, clipboard)
}

#[test]
fn a_flood_of_pastes_does_not_end_whoever_copied() {
    let mut server = screen();
    let (mut a, shell, [manager, device]) = connect(&mut server);
    a.open_window(&mut server, shell);
    let source = a.source(manager, &["text/plain"]);
    let serial = a.serial;
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
    a.roundtrip(&mut server);
    let (mut b, shell, _) = connect(&mut server);
    b.open_window(&mut server, shell);
    b.roundtrip(&mut server);
    let offer = b.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => *offer,
        _ => None,
    });
    let offer = offer.expect("a selection");
    // The one that copied is busy and reads nothing meanwhile.
    for _ in 0..400 {
        for _ in 0..20 {
            let into: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
            b.send(|out| wl_data_offer::req::receive(out, offer, "text/plain", into));
        }
        b.roundtrip(&mut server);
    }
    a.roundtrip(&mut server);
    assert_eq!(server.server().clients().count(), 2);
}

/// Dmabufs of one plane each, until `count` are made; the clients left and
/// the error told.
fn dmabufs(count: usize) -> (usize, Option<(u32, u32)>) {
    let mut s = sharing(4);
    for _ in 0..count {
        let params = s.params();
        s.plane(params, 0, pool_file(16_384), 256, TILED);
        s.immediately(params, (64, 64), ARGB, 0);
        s.client.pump(&mut s.server);
        if s.client.closed {
            break;
        }
    }
    (s.server.server().clients().count(), s.client.error())
}

#[test]
fn accepts_dmabufs_up_to_the_most_planes_a_client_may_hold_and_rejects_one_more() {
    assert_eq!(dmabufs(MAX_PLANES_HELD), (1, None));
    let (left, error) = dmabufs(MAX_PLANES_HELD + 1);
    assert_eq!(left, 0);
    let code = wire::proto::wl_display::error::NO_MEMORY;
    assert_eq!(error.map(|e| e.1), Some(code));
}
