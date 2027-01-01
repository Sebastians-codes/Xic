//! The clipboard for tools without a window, as `xic shot` uses it.

mod client;

use std::io::{Read, Write};

use client::{Seen, TestClient, screen};
use wire::proto::ext_data_control_device_v1::{self as device, error as device_error};
use wire::proto::ext_data_control_source_v1::{self as source, error as source_error};
use wire::proto::{
    Iface, ext_data_control_manager_v1 as manager, wl_data_device, wl_data_offer, xdg_toplevel,
};
use xic::event_loop::{EventLoop, Input};
use xic::server::Board;

struct Tool {
    c: TestClient,
    manager: u32,
    device: u32,
}

fn tool(server: &mut EventLoop) -> Tool {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let (manager, seat) = (c.bound("ext_data_control_manager_v1"), c.bound("wl_seat"));
    let device = c.new_object(Iface::ExtDataControlDeviceV1);
    c.send(|out| manager::req::get_data_device(out, manager, device, seat));
    c.roundtrip(server);
    Tool { c, manager, device }
}

impl Tool {
    fn source(&mut self, kind: &str) -> u32 {
        let (id, manager) = (
            self.c.new_object(Iface::ExtDataControlSourceV1),
            self.manager,
        );
        self.c
            .send(|out| manager::req::create_data_source(out, manager, id));
        self.offer(id, kind);
        id
    }

    fn offer(&mut self, id: u32, kind: &str) {
        self.c.send(|out| source::req::offer(out, id, kind));
    }

    fn copy(&mut self, id: Option<u32>) {
        let device = self.device;
        self.c
            .send(|out| device::req::set_selection(out, device, id));
    }
}

/// The last selection told of.
fn selected(c: &TestClient) -> Option<u32> {
    c.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => Some(*offer),
        _ => None,
    })?
}

#[test]
fn what_a_tool_copies_without_a_window_an_app_pastes() {
    let mut server = screen();
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let shell = app.shell();
    app.clipboard(shell);
    app.open_window(&mut server, shell);
    let mut tool = tool(&mut server);
    let source = tool.source("image/png");
    tool.copy(Some(source));
    tool.c.roundtrip(&mut server);
    // The app has the focus still, and hears of it at once.
    app.roundtrip(&mut server);
    let offer = selected(&app).expect("a selection");
    let (mut reader, writer) = std::io::pipe().unwrap();
    app.send(|out| wl_data_offer::req::receive(out, offer, "image/png", writer.into()));
    app.pump(&mut server);
    tool.c.roundtrip(&mut server);
    let kind = "image/png".to_owned();
    assert!(tool.c.seen.contains(&Seen::Send { source, kind }));
    let mut into = std::fs::File::from(tool.c.fds.remove(0));
    into.write_all(b"a picture").unwrap();
    drop(into);
    let mut pasted = String::new();
    reader.read_to_string(&mut pasted).unwrap();
    assert_eq!(pasted, "a picture");
}

#[test]
fn a_tool_hears_of_every_selection_and_a_replaced_one_is_cancelled() {
    let mut server = screen();
    let (mut a, mut b) = (tool(&mut server), tool(&mut server));
    // Told at once that there is none.
    assert!(b.c.seen.contains(&Seen::Selection(None)));
    assert!(b.c.seen.contains(&Seen::Primary(None)));
    let first = a.source("text/plain");
    a.copy(Some(first));
    a.c.roundtrip(&mut server);
    b.c.roundtrip(&mut server);
    let offer = selected(&b.c).expect("a selection");
    let kind = "text/plain".to_owned();
    assert!(b.c.seen.contains(&Seen::Offered { offer, kind }));
    // One that comes later hears of it too.
    assert!(selected(&tool(&mut server).c).is_some());
    let second = b.source("text/html");
    b.copy(Some(second));
    b.c.roundtrip(&mut server);
    a.c.roundtrip(&mut server);
    assert!(a.c.seen.contains(&Seen::Cancelled(first)));
    b.copy(None);
    b.c.roundtrip(&mut server);
    a.c.roundtrip(&mut server);
    assert_eq!(selected(&a.c), None);
}

#[test]
fn a_tool_that_goes_takes_its_selection_along() {
    let mut server = screen();
    let (mut a, mut b) = (tool(&mut server), tool(&mut server));
    let source = a.source("text/plain");
    a.copy(Some(source));
    a.c.roundtrip(&mut server);
    a.c.send(|out| source::req::destroy(out, source));
    a.c.roundtrip(&mut server);
    b.c.roundtrip(&mut server);
    assert_eq!(selected(&b.c), None);
}

#[test]
fn rejects_a_source_used_twice_or_changed_after_its_use() {
    let mut server = screen();
    let mut twice = tool(&mut server);
    let source = twice.source("text/plain");
    twice.copy(Some(source));
    twice.copy(Some(source));
    twice.c.pump(&mut server);
    let expected = (twice.device, device_error::USED_SOURCE);
    assert_eq!(twice.c.error(), Some(expected));
    let mut changed = tool(&mut server);
    let source = changed.source("text/plain");
    changed.copy(Some(source));
    changed.offer(source, "text/html");
    changed.c.pump(&mut server);
    let expected = (source, source_error::INVALID_OFFER);
    assert_eq!(changed.c.error(), Some(expected));
}

/// Covers the screen; what unlocks it.
fn locked(server: &mut EventLoop) -> (TestClient, u32) {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let shell = c.shell();
    let manager = c.bound("ext_session_lock_manager_v1");
    let output = c.bound("wl_output");
    let lock = c.lock(manager);
    let surface = c.surface(shell.graphics);
    let cover = c.lock_surface(lock, surface, output);
    c.roundtrip(server);
    let (serial, size) = c.cover(cover);
    c.ack_cover(cover, serial);
    let buffer = c.painted(shell.graphics, size, 0);
    c.attach(surface, Some(buffer));
    c.commit(surface);
    c.roundtrip(server);
    server.input(Input::Frame);
    c.roundtrip(server);
    (c, lock)
}

#[test]
fn a_tool_hears_of_nothing_while_locked_and_catches_up_on_unlock() {
    let mut server = screen();
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let shell = app.shell();
    app.open_window(&mut server, shell);
    let mut before = tool(&mut server);
    let (mut locker, lock) = locked(&mut server);
    before.c.roundtrip(&mut server);
    before.c.seen.clear();
    let mut during = tool(&mut server);
    let types = Some(vec!["text/plain".to_owned()]);
    server.input(Input::HostSelection(Board::Clipboard, types));
    for c in [&mut before.c, &mut during.c] {
        c.roundtrip(&mut server);
        let told = |e: &Seen| matches!(e, Seen::Selection(_) | Seen::Primary(_));
        assert!(!c.seen.iter().any(told), "{:?}", c.seen);
    }
    locker.unlock(lock);
    locker.roundtrip(&mut server);
    for c in [&mut before.c, &mut during.c] {
        c.roundtrip(&mut server);
        assert!(selected(c).is_some(), "{:?}", c.seen);
    }
}

/// Whether the tools are told that the last of what they heard is a secret.
fn is_secret(c: &TestClient) -> bool {
    let offer = selected(c).expect("a selection");
    let kind = xic::config::SECRET_KIND.to_owned();
    c.seen.contains(&Seen::Offered { offer, kind })
}

#[test]
fn what_a_program_copies_that_nothing_is_to_be_kept_of_is_marked_for_tools_alone() {
    let mut server = screen();
    let mut app = TestClient::connect(&mut server);
    app.get_registry();
    app.roundtrip(&mut server);
    let shell = app.shell();
    let [manager, device] = app.clipboard(shell);
    app.keyboard(shell);
    let window = app.open_window(&mut server, shell);
    let toplevel = window.toplevel;
    app.send(|out| xdg_toplevel::req::set_app_id(out, toplevel, "com.example.Vault"));
    app.roundtrip(&mut server);
    let mut tool = tool(&mut server);
    let mut copies = |server: &mut EventLoop, tool: &mut Tool| {
        let source = app.source(manager, &["text/plain"]);
        let serial = app.serial;
        app.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
        app.roundtrip(server);
        tool.c.roundtrip(server);
        assert!(!is_secret(&app), "the app's own affair");
        is_secret(&tool.c)
    };
    assert!(!copies(&mut server, &mut tool));
    for (programs, secret) in [("vault,other", true), ("Example", false), ("none", false)] {
        let (key, value) = ("copies-except".to_owned(), programs.to_owned());
        server.input(Input::Set { key, value });
        assert_eq!(copies(&mut server, &mut tool), secret, "{programs}");
    }
}
