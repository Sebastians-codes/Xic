//! The open overview's rows keep clear of what the shell's bar and dock show,
//! whether or not they keep a zone from the windows, and nothing else does.

mod client;
mod panel;

use layout::{Rect, WorkspaceId};
use wire::proto::wl_surface;
use wire::proto::zwlr_layer_shell_v1::layer;
use wire::proto::zwlr_layer_surface_v1::anchor;
use xic::event_loop::EventLoop;
use xic::input::bindings::key;

use panel::*;

const LOGO: u32 = 0x40;
const TOP: u32 = anchor::TOP;
const LEFT: u32 = anchor::LEFT;

/// Shows a surface named `namespace`, of `size`, taking the pointer in
/// `input` alone, as xiq's bar and dock do in what of them shows.
fn show(p: &mut Panel, server: &mut EventLoop, namespace: &str, a: Ask, input: [i32; 4]) -> Up {
    let surface = p.c.surface(p.s.graphics);
    let layered =
        p.c.named_layer_surface(p.shell, surface, a.layer, namespace);
    p.c.anchor(layered, a.anchor, a.size);
    p.c.zone(layered, a.zone);
    let up = Up { surface, layered };
    p.c.commit(surface);
    p.c.roundtrip(server);
    takes(p, up, input);
    p.show(server, up, a.colour);
    up
}

fn takes(p: &mut Panel, up: Up, [x, y, w, h]: [i32; 4]) {
    let region = p.c.region(p.s.graphics);
    p.c.send(|out| wire::proto::wl_region::req::add(out, region, x, y, w, h));
    p.c.send(|out| wl_surface::req::set_input_region(out, up.surface, Some(region)));
}

/// Where the overview draws the focused workspace's row, opened now.
fn row(server: &mut EventLoop) -> Rect {
    keys(server, LOGO, key::TAB);
    server.picture();
    let layout = server.desktop().layout();
    assert!(layout.overview_open());
    let window = layout.focus().expect("a window");
    let zoom = layout.zoom(layout.workspace_of(window).expect("on one"));
    zoom.expect("zoomed")
        .rect(Rect::new(0, 0, SCREEN.0, SCREEN.1))
}

fn close(server: &mut EventLoop) {
    keys(server, LOGO, key::TAB);
    server.picture();
}

fn bar_of(height: u32, zone: i32) -> Ask {
    Ask {
        zone,
        ..ask(layer::TOP, BAR, (0, height), WHITE)
    }
}

fn set_up() -> (EventLoop, App, Panel) {
    let mut server = server();
    let a = app(&mut server);
    let p = panel(&mut server);
    (server, a, p)
}

#[test]
fn rows_keep_under_a_bar_that_shows_and_keeps_no_zone() {
    let (mut server, _a, mut p) = set_up();
    let plain = row(&mut server);
    close(&mut server);
    let size = window_at(&server).size;
    // A notch: the surface is taller and narrower than what shows of it.
    let notch = Ask {
        zone: -1,
        ..ask(layer::TOP, TOP, (200, 90), WHITE)
    };
    show(&mut p, &mut server, "xiq", notch, [60, 0, 80, 60]);
    let under = row(&mut server);
    // Two rows, the window's and the empty one under it, in the middle of
    // the 240 left.
    assert_eq!(under, Rect::new(128, 67, 144, 108), "was {plain:?}");
    assert_eq!(window_at(&server).size, size, "an app was resized");
}

#[test]
fn rows_keep_beside_a_dock_that_shows() {
    let (mut server, _a, mut p) = set_up();
    let dock = Ask {
        zone: -1,
        ..ask(layer::TOP, LEFT, (90, 200), WHITE)
    };
    show(&mut p, &mut server, "xiq-dock", dock, [0, 0, 80, 200]);
    let beside = row(&mut server);
    // In the middle of the 320 left.
    assert_eq!(beside.loc.x + beside.size.w / 2, 240, "{beside:?}");
}

#[test]
fn a_hidden_bar_takes_no_room_and_other_layers_take_none() {
    let (mut server, _a, mut p) = set_up();
    let plain = row(&mut server);
    close(&mut server);
    // Tucked away, a strip at the edge stays to call it back.
    show(&mut p, &mut server, "xiq", bar_of(60, -1), [0, 0, 400, 4]);
    // What is neither bar nor dock takes none, however much it shows.
    show(&mut p, &mut server, "osd", bar_of(80, -1), [0, 0, 400, 80]);
    assert_eq!(row(&mut server), plain);
}

#[test]
fn rows_hold_still_while_the_bar_comes_and_goes() {
    let (mut server, _a, mut p) = set_up();
    let up = show(&mut p, &mut server, "xiq", bar_of(60, -1), [0, 0, 400, 4]);
    let open = row(&mut server);
    takes(&mut p, up, [0, 0, 400, 60]);
    p.c.commit(up.surface);
    p.c.roundtrip(&mut server);
    server.picture();
    let layout = server.desktop().layout();
    let zoom = layout.zoom(WorkspaceId(0)).expect("open");
    assert_eq!(zoom.rect(Rect::new(0, 0, SCREEN.0, SCREEN.1)), open);
    close(&mut server);
    assert!(
        row(&mut server).loc.y > open.loc.y,
        "asked anew when opened"
    );
}
