//! Drags across nested xic's window: the host's onto our clients, and our
//! clients' out onto the host.

mod client;
mod host;

use std::io::{Read, Write};
use std::os::fd::OwnedFd;

use client::{Seen, Shell, TestClient};
use host::Host;
use host::sharing::{ENTERED, OFFER};
use wire::proto::wl_data_device_manager::dnd_action::{COPY, MOVE};
use wire::proto::{wl_data_device, wl_data_offer, wl_data_source, wl_surface};
use xic::desktop::Options;
use xic::event_loop::EventLoop;

const KIND: &str = "text/uri-list";
/// The serial of the host's press of the button.
const PRESS: u32 = 33;

struct Nested {
    host: Host,
    server: EventLoop,
    c: TestClient,
    s: Shell,
    manager: u32,
    device: u32,
    window: u32,
}

fn pump(n: &mut Nested) {
    for _ in 0..3 {
        n.c.pump(&mut n.server);
        n.host.pump(&mut n.server);
    }
}

/// A client with a window in nested xic.
fn nested() -> Nested {
    let options = Options {
        demo: 0,
        alt_is_mod: false,
    };
    let (mut host, mut server) = Host::start((400, 300), options);
    host.pump(&mut server);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let [manager, device] = c.clipboard(s);
    c.pointer(s);
    let window = c.open_window(&mut server, s).surface;
    let mut n = Nested {
        host,
        server,
        c,
        s,
        manager,
        device,
        window,
    };
    pump(&mut n);
    n.c.seen.clear();
    n
}

fn offer(n: &Nested) -> u32 {
    let found = n.c.seen.iter().rev().find_map(|e| match e {
        Seen::DragEnter { offer, .. } => *offer,
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no drag: {:?}", n.c.seen))
}

/// The host drags over the window, and the client there takes it.
fn taken() -> (Nested, u32) {
    let mut n = nested();
    n.host.drag_enter(OFFER, (5, 5), KIND, COPY | MOVE);
    pump(&mut n);
    let offer = offer(&n);
    n.c.send(|out| wl_data_offer::req::accept(out, offer, 0, Some(KIND)));
    n.c.send(|out| wl_data_offer::req::set_actions(out, offer, COPY | MOVE, MOVE));
    pump(&mut n);
    n.host.drag_settle(MOVE);
    pump(&mut n);
    (n, offer)
}

fn receive(n: &mut Nested, offer: u32) -> std::io::PipeReader {
    let (reader, writer) = std::io::pipe().unwrap();
    n.c.send(|out| wl_data_offer::req::receive(out, offer, KIND, writer.into()));
    pump(n);
    reader
}

fn through(from: OwnedFd, mut reader: std::io::PipeReader) -> String {
    let mut into = std::fs::File::from(from);
    into.write_all(b"file:///a").unwrap();
    drop(into);
    let mut got = String::new();
    reader.read_to_string(&mut got).unwrap();
    got
}

#[test]
fn a_drag_of_the_hosts_is_taken_dropped_and_finished_by_a_client() {
    let (mut n, offer) = taken();
    let surface = n.window;
    // The window's surface starts four pixels in.
    let entered = Seen::DragEnter {
        surface,
        at: (1, 1),
        offer: Some(offer),
    };
    assert!(n.c.seen.contains(&entered), "{:?}", n.c.seen);
    assert!(n.c.seen.contains(&Seen::SourceActions(COPY | MOVE)));
    let actions = n.c.seen.iter();
    let moves = actions.filter(|&e| *e == Seen::Action(offer, MOVE));
    assert_eq!(moves.count(), 1);
    let accepted = (OFFER, ENTERED, Some(KIND.to_owned()));
    assert_eq!(n.host.sharing.drags.accepts.last(), Some(&accepted));
    assert_eq!(n.host.sharing.drags.wishes, [(OFFER, COPY | MOVE, MOVE)]);
    n.host.drag_motion(6, 6);
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::DragMotion(2, 2)));
    n.host.drag_drop();
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::Dropped));
    let reader = receive(&mut n, offer);
    let (kind, fd) = n.host.sharing.receives.remove(0);
    assert_eq!(kind, KIND);
    assert_eq!(through(fd, reader), "file:///a");
    n.c.send(|out| wl_data_offer::req::finish(out, offer));
    pump(&mut n);
    assert_eq!(n.host.sharing.drags.finished, [OFFER]);
    assert_eq!(n.host.sharing.drags.destroyed, [OFFER]);
}

#[test]
fn a_drag_of_the_hosts_that_leaves_takes_its_offer_with_it() {
    let (mut n, offer) = taken();
    n.host.drag_leave();
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::DragLeave));
    assert_eq!(n.host.sharing.drags.destroyed, [OFFER]);
    assert!(!n.server.server().dragging());
    receive(&mut n, offer);
    assert!(n.host.sharing.receives.is_empty());
}

#[test]
fn a_drop_nobody_takes_is_not_finished() {
    let mut n = nested();
    n.host.drag_enter(OFFER, (5, 5), KIND, COPY);
    pump(&mut n);
    n.host.drag_drop();
    pump(&mut n);
    assert!(!n.c.seen.contains(&Seen::Dropped));
    assert!(n.c.seen.contains(&Seen::DragLeave));
    assert_eq!(n.host.sharing.drags.destroyed, [OFFER]);
    assert!(n.host.sharing.drags.finished.is_empty());
}

#[test]
fn an_offer_of_an_earlier_drag_cannot_read_the_next_one() {
    let (mut n, old) = taken();
    n.host.drag_drop();
    pump(&mut n);
    n.host.drag_enter(OFFER + 1, (5, 5), KIND, COPY);
    pump(&mut n);
    receive(&mut n, old);
    assert!(n.host.sharing.receives.is_empty());
    let new = offer(&n);
    receive(&mut n, new);
    assert_eq!(n.host.sharing.receives.len(), 1);
}

/// The client presses the button over its window and drags from there.
fn dragging(icon: bool) -> (Nested, u32) {
    let mut n = nested();
    n.host.enter_pointer();
    n.host.motion(5, 5);
    n.host.button(PRESS, true);
    pump(&mut n);
    let source = n.c.drag_source(n.manager, KIND);
    let icon = icon.then(|| n.c.window(n.s.graphics).0);
    let (device, window, serial) = (n.device, n.window, n.c.pointer_serial);
    n.c.send(|out| {
        wl_data_device::req::start_drag(out, device, Some(source), window, icon, serial)
    });
    // Where the icon lies counts from the drag's start.
    if let Some(icon) = icon {
        n.c.send(|out| wl_surface::req::offset(out, icon, -2, -3));
        n.c.commit(icon);
    }
    pump(&mut n);
    (n, source)
}

#[test]
fn a_drag_inside_the_window_stays_ours() {
    let (mut n, _) = dragging(false);
    n.host.motion(9, 9);
    pump(&mut n);
    assert!(n.host.sharing.drags.started.is_empty());
    assert!(n.server.server().dragging());
}

#[test]
fn a_drag_that_leaves_the_window_is_the_hosts_with_the_presss_serial() {
    let (mut n, source) = dragging(false);
    n.host.motion(-3, 5);
    pump(&mut n);
    let ours = n.host.sharing.source;
    let [started] = n.host.sharing.drags.started[..] else {
        panic!("{:?}", n.host.sharing.drags.started);
    };
    assert_eq!((started.0, started.2, started.3), (Some(ours), None, PRESS));
    assert_eq!(n.host.sharing.types, [KIND]);
    assert_eq!(n.host.sharing.drags.allowed, Some(COPY | MOVE));
    n.host.leave_pointer();
    n.host.source_says(|out, s| {
        wl_data_source::ev::target(out, s, Some(KIND))?;
        wl_data_source::ev::action(out, s, MOVE)
    });
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::Target(Some(KIND.to_owned()))));
    assert!(n.c.seen.contains(&Seen::Action(source, MOVE)));
    n.host.source_says(wl_data_source::ev::dnd_drop_performed);
    let (reader, writer) = std::io::pipe().unwrap();
    n.host.paste(KIND, writer.into());
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::Performed(source)));
    assert_eq!(through(n.c.fds.remove(0), reader), "file:///a");
    n.host.source_says(wl_data_source::ev::dnd_finished);
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::Finished(source)));
    assert!(!n.c.seen.contains(&Seen::Cancelled(source)));
    assert_eq!(n.host.sharing.destroyed, [ours]);
}

#[test]
fn a_release_the_host_left_to_us_cancels_the_drag_it_never_took() {
    let (mut n, source) = dragging(false);
    n.host.motion(-3, 5);
    pump(&mut n);
    n.host.button(PRESS + 1, false);
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::Cancelled(source)));
    assert_eq!(n.host.sharing.destroyed, [n.host.sharing.source]);
}

#[test]
fn a_source_destroyed_while_the_host_drags_it_ends_the_hosts() {
    let (mut n, source) = dragging(false);
    n.host.motion(500, 5);
    pump(&mut n);
    n.c.send(|out| wl_data_source::req::destroy(out, source));
    pump(&mut n);
    assert_eq!(n.host.sharing.destroyed, [n.host.sharing.source]);
}

#[test]
fn a_drags_icon_goes_to_the_host_with_its_offset() {
    let (mut n, source) = dragging(true);
    n.host.motion(-3, 5);
    pump(&mut n);
    let icon = n.host.sharing.drags.started[0].2.expect("an icon");
    let attached = n.host.attached_elsewhere.iter().find(|a| a.0 == icon);
    assert!(attached.is_some_and(|a| a.1.is_some()));
    assert!(n.host.offsets.contains(&(icon, -2, -3)));
    n.host.source_says(wl_data_source::ev::cancelled);
    pump(&mut n);
    assert!(n.c.seen.contains(&Seen::Cancelled(source)));
}

#[test]
fn nothing_of_the_hosts_drags_onto_a_locked_screen() {
    let mut n = nested();
    let mut locker = TestClient::connect_trusted(&mut n.server);
    locker.get_registry();
    locker.pump(&mut n.server);
    locker.shell();
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.pump(&mut n.server);
    n.host.drag_enter(OFFER, (5, 5), KIND, COPY);
    pump(&mut n);
    assert!(n.server.server().locked());
    assert!(!n.server.server().dragging());
}
