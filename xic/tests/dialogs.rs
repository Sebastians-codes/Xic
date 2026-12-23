//! `xdg-dialog-v1`: whether a window is a modal dialog is kept with it, for
//! as long as its object and itself are there.

mod client;

use client::{Shell, TestClient, Window, screen};
use wire::proto::{Iface, xdg_dialog_v1, xdg_wm_dialog_v1 as manager};
use xic::event_loop::EventLoop;
use xic::shell::Kind;

fn setup() -> (EventLoop, TestClient, Shell, Window, u32) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let window = c.open_window(&mut server, s);
    let made = dialog(&mut c, window.toplevel);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    (server, c, s, window, made)
}

fn dialog(c: &mut TestClient, toplevel: u32) -> u32 {
    let from = c.bound("xdg_wm_dialog_v1");
    let id = c.new_object(Iface::XdgDialogV1);
    c.send(|out| manager::req::get_xdg_dialog(out, from, id, toplevel));
    id
}

/// Whether each window there is says it is modal.
fn modal(server: &EventLoop) -> Vec<bool> {
    let clients = server.server().clients();
    let shells = clients.flat_map(|(_, c)| c.resources.shell.iter());
    let toplevels = shells.filter_map(|(_, x)| match &x.kind {
        Kind::Toplevel(t) => Some(t.modal),
        _ => None,
    });
    toplevels.collect()
}

#[test]
fn a_dialog_is_modal_from_when_it_says_so_until_its_object_goes() {
    let (mut server, mut c, _, window, id) = setup();
    assert_eq!(modal(&server), [false]);
    c.send(|out| xdg_dialog_v1::req::set_modal(out, id));
    c.roundtrip(&mut server);
    assert_eq!(modal(&server), [true]);
    c.send(|out| xdg_dialog_v1::req::unset_modal(out, id));
    c.roundtrip(&mut server);
    assert_eq!(modal(&server), [false]);
    c.send(|out| xdg_dialog_v1::req::set_modal(out, id));
    c.send(|out| xdg_dialog_v1::req::destroy(out, id));
    c.roundtrip(&mut server);
    assert_eq!(modal(&server), [false]);
    dialog(&mut c, window.toplevel);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
}

#[test]
fn a_dialog_whose_window_is_gone_does_nothing() {
    let (mut server, mut c, s, window, id) = setup();
    c.destroy_toplevel(window);
    c.open_window(&mut server, s);
    c.send(|out| xdg_dialog_v1::req::set_modal(out, id));
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    assert_eq!(modal(&server), [false]);
}

#[test]
fn a_second_dialog_object_for_a_window_is_an_error() {
    let (mut server, mut c, _, window, _) = setup();
    dialog(&mut c, window.toplevel);
    c.pump(&mut server);
    let code = c.error().map(|e| e.1);
    assert_eq!(code, Some(manager::error::ALREADY_USED));
}
