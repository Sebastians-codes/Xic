//! Copy and paste between xic's own clients.

mod client;

use std::io::{Read, Write};

use client::{Scenario, Seen, Shell, TestClient, screen};
use wire::proto::{wl_data_device, wl_data_offer, wl_display};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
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

/// Sets the primary selection with this serial.
fn select(c: &mut TestClient, device: u32, source: u32, serial: u32) {
    use wire::proto::zwp_primary_selection_device_v1::req;
    c.send(|out| req::set_selection(out, device, Some(source), serial));
}

fn primary(c: &TestClient) -> Option<u32> {
    c.seen.iter().rev().find_map(|e| match e {
        Seen::Primary(offer) => Some(*offer),
        _ => None,
    })?
}

#[test]
fn the_focused_client_sets_the_primary_selection_and_others_are_offered_it() {
    let mut server = screen();
    let (mut a, shell, _) = connect(&mut server);
    let [manager, device] = a.primary(shell);
    a.open_window(&mut server, shell);
    let source = a.primary_source(manager, "text/plain");
    let serial = a.serial;
    select(&mut a, device, source, serial);
    a.roundtrip(&mut server);
    assert!(!a.seen.contains(&Seen::Cancelled(source)));
    let (mut b, shell_b, _) = connect(&mut server);
    b.primary(shell_b);
    b.open_window(&mut server, shell_b);
    b.roundtrip(&mut server);
    let offer = primary(&b).expect("a selection");
    let kind = "text/plain".to_owned();
    assert!(b.seen.contains(&Seen::Offered { offer, kind }));
}

#[test]
fn the_primary_selection_is_refused_without_focus_or_a_serial() {
    let mut server = screen();
    let (mut thief, shell, _) = connect(&mut server);
    let [manager, device] = thief.primary(shell);
    thief.open_window(&mut server, shell);
    thief.roundtrip(&mut server);
    let guessed = thief.primary_source(manager, "a");
    select(&mut thief, device, guessed, 0xdead_beef);
    thief.roundtrip(&mut server);
    assert!(thief.seen.contains(&Seen::Cancelled(guessed)));
    let (mut other, other_shell, _) = connect(&mut server);
    other.open_window(&mut server, other_shell);
    let unfocused = thief.primary_source(manager, "a");
    let serial = thief.serial;
    select(&mut thief, device, unfocused, serial);
    thief.roundtrip(&mut server);
    assert!(thief.seen.contains(&Seen::Cancelled(unfocused)));
}

/// More pointer input than a client's recent serials are kept for.
fn click_many(server: &mut EventLoop, c: &mut TestClient) {
    server.input(Input::Backend(Event::Pointer { x: 5, y: 5 }));
    for _ in 0..40 {
        for pressed in [true, false] {
            let code = 0x110;
            server.input(Input::Backend(Event::Button { code, pressed }));
        }
        c.roundtrip(server);
    }
}

/// As an X11 program's copies do: the satellite names the serial the
/// keyboard came in with, however much pointer input there was since.
#[test]
fn the_serial_the_keyboard_came_in_with_holds_while_it_stays() {
    let mut server = screen();
    let (mut a, shell, [manager, device]) = connect(&mut server);
    a.pointer(shell);
    a.open_window(&mut server, shell);
    a.roundtrip(&mut server);
    let entered = a.serial;
    click_many(&mut server, &mut a);
    let source = a.source(manager, &["a"]);
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(source), entered));
    a.roundtrip(&mut server);
    assert!(!a.seen.contains(&Seen::Cancelled(source)), "{:?}", a.seen);
}

#[test]
fn the_serial_of_an_earlier_visit_of_the_keyboard_stops_holding() {
    let mut server = screen();
    let (mut a, shell, [manager, device]) = connect(&mut server);
    a.pointer(shell);
    a.open_window(&mut server, shell);
    a.roundtrip(&mut server);
    let earlier = a.serial;
    // Another window takes the keyboard and leaves again.
    let (mut b, other, _) = connect(&mut server);
    b.open_window(&mut server, other);
    drop(b);
    a.roundtrip(&mut server);
    assert_ne!(a.serial, earlier, "the keyboard came back");
    click_many(&mut server, &mut a);
    let source = a.source(manager, &["a"]);
    a.send(|out| wl_data_device::req::set_selection(out, device, Some(source), earlier));
    a.roundtrip(&mut server);
    assert!(a.seen.contains(&Seen::Cancelled(source)));
}

/// Sets the selection with `serial`; whether xic took it.
fn taken(
    server: &mut EventLoop,
    c: &mut TestClient,
    [manager, device]: [u32; 2],
    serial: u32,
) -> bool {
    c.seen.clear();
    let source = c.source(manager, &["a"]);
    c.send(|out| wl_data_device::req::set_selection(out, device, Some(source), serial));
    c.roundtrip(server);
    !c.seen.contains(&Seen::Cancelled(source))
}

/// A key typed in an X11 program, then many clicks, then a copy from its
/// menu: the satellite names the key's release.
#[test]
fn the_serial_of_a_key_typed_during_this_visit_holds_through_any_number_of_clicks() {
    let mut server = screen();
    let (mut a, shell, clipboard) = connect(&mut server);
    a.pointer(shell);
    a.open_window(&mut server, shell);
    a.roundtrip(&mut server);
    let entered = a.serial;
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code: 30, pressed }));
    }
    a.roundtrip(&mut server);
    let released = a.serial;
    assert_ne!(released, entered);
    click_many(&mut server, &mut a);
    let first_click = a.pointer_serial;
    for _ in 0..3 {
        click_many(&mut server, &mut a);
    }
    for serial in [released, entered, first_click, a.pointer_serial] {
        assert!(taken(&mut server, &mut a, clipboard, serial), "{serial:x}");
    }
}

#[test]
fn serials_from_before_this_visit_of_the_keyboard_or_never_sent_are_refused() {
    let mut server = screen();
    let (mut a, shell, clipboard) = connect(&mut server);
    a.pointer(shell);
    a.open_window(&mut server, shell);
    a.roundtrip(&mut server);
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code: 30, pressed }));
    }
    a.roundtrip(&mut server);
    let earlier = a.serial;
    let (mut b, other, theirs) = connect(&mut server);
    b.open_window(&mut server, other);
    b.roundtrip(&mut server);
    let others = b.serial;
    // While another has the keyboard, nothing of ours holds.
    assert!(!taken(&mut server, &mut a, clipboard, earlier));
    assert!(taken(&mut server, &mut b, theirs, others));
    drop(b);
    a.roundtrip(&mut server);
    let now = a.serial;
    for serial in [earlier, others, now + 1000, 0] {
        assert!(!taken(&mut server, &mut a, clipboard, serial), "{serial:x}");
    }
    assert!(taken(&mut server, &mut a, clipboard, now));
}
