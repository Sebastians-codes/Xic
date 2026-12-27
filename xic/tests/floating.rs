//! Floating windows: dialogs that float by themselves, Mod+V, what is drawn
//! and clicked first.

mod client;

use std::time::Duration;

use client::{Seen, Shell, TestClient, Window, screen};
use layout::{Placement, Rect, Size, WindowId};
use wire::proto::xdg_toplevel::state;
use wire::proto::{xdg_surface, xdg_toplevel};
use xic::backend::Event;
use xic::desktop::settings::Change;
use xic::desktop::{Desktop, Options};
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;
use xic::render::scene::{Content, Scene};

const LOGO: u32 = 0x40;
const SHIFT: u32 = 0x01;

fn setup() -> (EventLoop, TestClient, Shell) {
    let mut server = screen();
    let mut client = TestClient::connect(&mut server);
    client.get_registry();
    client.roundtrip(&mut server);
    let shell = client.shell();
    client.roundtrip(&mut server);
    (server, client, shell)
}

fn chord(server: &mut EventLoop, code: u32) {
    chord_with(server, LOGO, code);
}

fn chord_with(server: &mut EventLoop, held: u32, code: u32) {
    let pressed = |pressed| Event::Key { code, pressed };
    for event in [
        Event::Modifiers(held),
        pressed(true),
        pressed(false),
        Event::Modifiers(0),
    ] {
        server.input(Input::Backend(event));
    }
}

fn open(server: &mut EventLoop, c: &mut TestClient, s: Shell) -> Window {
    let window = c.open_window(server, s);
    c.roundtrip(server);
    window
}

/// Opens a toplevel that says `what` of itself first, `size` large.
fn open_as(
    server: &mut EventLoop,
    c: &mut TestClient,
    s: Shell,
    size: (i32, i32),
    what: impl FnOnce(&mut TestClient, Window),
) -> Window {
    let window = c.unmapped(s);
    what(c, window);
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    geometry(c, window, size);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

fn geometry(c: &mut TestClient, window: Window, (w, h): (i32, i32)) {
    c.send(|out| xdg_surface::req::set_window_geometry(out, window.xdg, 0, 0, w, h));
}

fn dialog(server: &mut EventLoop, c: &mut TestClient, s: Shell, parent: Window) -> Window {
    open_as(server, c, s, (400, 300), |c, w| {
        c.send(|out| xdg_toplevel::req::set_parent(out, w.toplevel, Some(parent.toplevel)));
    })
}

fn fixed(c: &mut TestClient, window: Window) {
    c.send(|out| xdg_toplevel::req::set_min_size(out, window.toplevel, 400, 300));
    c.send(|out| xdg_toplevel::req::set_max_size(out, window.toplevel, 400, 300));
}

/// The layout's windows in the order they arrived, placed.
fn placed(server: &EventLoop) -> Vec<(WindowId, Placement)> {
    let layout = server.desktop().layout();
    let ws = layout.workspace(layout.current_workspace()).unwrap();
    let tiled = ws.columns().iter().flat_map(|c| c.windows());
    let all = tiled.chain(ws.floating());
    all.map(|&w| (w, layout.placement(w).unwrap())).collect()
}

fn floats(server: &EventLoop) -> Vec<Rect> {
    let all = placed(server).into_iter().filter(|p| p.1.floating);
    all.map(|p| p.1.rect).collect()
}

fn is_tiled(c: &TestClient, window: Window) -> bool {
    c.has_state(window, state::TILED_LEFT)
}

#[test]
fn accepts_a_dialog_floating_at_its_own_size_over_its_parent() {
    let (mut server, mut c, s) = setup();
    let parent = open(&mut server, &mut c, s);
    let under = placed(&server)[0].1.rect;
    let window = dialog(&mut server, &mut c, s, parent);
    let [rect] = floats(&server)[..] else {
        panic!("{}", server.desktop().layout().dump());
    };
    assert_eq!((rect.size.w, rect.size.h), (400, 300));
    assert_eq!(rect.loc.x, under.loc.x + (under.size.w - 400) / 2);
    assert_eq!(c.told(window).0, (400, 300));
    assert!(!is_tiled(&c, window) && is_tiled(&c, parent));
}

#[test]
fn accepts_a_window_of_one_size_floating_and_says_no_size_at_first() {
    let (mut server, mut c, s) = setup();
    let window = c.unmapped(s);
    fixed(&mut c, window);
    c.commit(window.surface);
    c.pump(&mut server);
    assert_eq!(c.told(window).0, (0, 0));
    assert!(!is_tiled(&c, window));
    open_as(&mut server, &mut c, s, (400, 300), fixed);
    assert_eq!(floats(&server).len(), 1);
}

#[test]
fn rejects_floating_a_window_with_only_a_minimum_or_asking_for_the_screen() {
    let (mut server, mut c, s) = setup();
    open_as(&mut server, &mut c, s, (400, 300), |c, w| {
        c.send(|out| xdg_toplevel::req::set_min_size(out, w.toplevel, 400, 300));
    });
    open_as(&mut server, &mut c, s, (400, 300), |c, w| {
        fixed(c, w);
        c.send(|out| xdg_toplevel::req::set_fullscreen(out, w.toplevel, None));
    });
    assert!(floats(&server).is_empty());
}

fn float_all(server: &mut EventLoop, on: bool) {
    server.input(Input::Set {
        key: "new-windows".into(),
        value: if on { "float" } else { "tile" }.into(),
    });
}

#[test]
fn accepts_new_windows_floating_at_their_own_size_until_told_to_tile() {
    let (mut server, mut c, s) = setup();
    let tiled = open(&mut server, &mut c, s);
    let was = c.told(tiled).0;
    float_all(&mut server, true);
    c.roundtrip(&mut server);
    assert!(!is_tiled(&c, tiled) && c.told(tiled).0 == was);
    // It hears before it draws that it may choose its size.
    let window = c.unmapped(s);
    c.commit(window.surface);
    c.pump(&mut server);
    assert_eq!(c.told(window).0, (0, 0));
    assert!(!is_tiled(&c, window));
    open_as(&mut server, &mut c, s, (400, 300), |_, _| {});
    let sizes: Vec<_> = floats(&server)
        .iter()
        .map(|f| (f.size.w, f.size.h))
        .collect();
    assert_eq!(sizes, [was, (400, 300)]);
    float_all(&mut server, false);
    let window = open(&mut server, &mut c, s);
    assert!(is_tiled(&c, window) && is_tiled(&c, tiled));
    assert!(floats(&server).is_empty(), "those that floated are tiled");
}

#[test]
fn accepts_one_that_opens_fullscreen_floating_once_it_stops() {
    let (mut server, mut c, s) = setup();
    float_all(&mut server, true);
    let window = open_as(&mut server, &mut c, s, (400, 300), |c, w| {
        c.send(|out| xdg_toplevel::req::set_fullscreen(out, w.toplevel, None));
    });
    assert!(floats(&server).is_empty());
    assert!(c.has_state(window, state::FULLSCREEN));
    c.send(|out| xdg_toplevel::req::unset_fullscreen(out, window.toplevel));
    c.roundtrip(&mut server);
    assert_eq!(floats(&server).len(), 1);
}

#[test]
fn accepts_a_float_resizing_itself_without_telling_it_the_old_size() {
    let (mut server, mut c, s) = setup();
    let parent = open(&mut server, &mut c, s);
    let window = dialog(&mut server, &mut c, s, parent);
    c.acknowledge(window.xdg);
    geometry(&mut c, window, (500, 350));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(floats(&server)[0].size.w, 500);
    // Losing the focus is another configure: it says the new size too.
    server.input(Input::Backend(Event::Pointer { x: 5, y: 100 }));
    c.roundtrip(&mut server);
    assert_eq!(c.told(window).0, (500, 350));
}

#[test]
fn accepts_mod_v_floating_the_focused_window_and_back() {
    let (mut server, mut c, s) = setup();
    let first = open(&mut server, &mut c, s);
    let second = open(&mut server, &mut c, s);
    chord(&mut server, key::V);
    c.roundtrip(&mut server);
    assert_eq!(floats(&server).len(), 1);
    assert!(!is_tiled(&c, second) && is_tiled(&c, first));
    chord(&mut server, key::V);
    c.roundtrip(&mut server);
    assert!(floats(&server).is_empty());
    assert!(is_tiled(&c, second));
}

#[test]
fn accepts_the_pointer_and_the_picture_taking_a_float_first() {
    let (mut server, mut c, s) = setup();
    let parent = open(&mut server, &mut c, s);
    dialog(&mut server, &mut c, s, parent);
    let tiled = placed(&server)[0].0;
    let (float, over) = placed(&server)[1];
    let pointer = |server: &mut EventLoop, x, y| {
        server.input(Input::Backend(Event::Pointer { x, y }));
    };
    pointer(&mut server, 5, 100);
    assert_eq!(server.desktop().layout().focus(), Some(tiled));
    pointer(&mut server, over.rect.loc.x + 10, over.rect.loc.y + 10);
    assert_eq!(server.desktop().layout().focus(), Some(float));
}

#[test]
fn accepts_a_float_drawn_over_the_tiles_and_their_focus_ring() {
    let mut desktop = Desktop::new(Options {
        demo: 2,
        alt_is_mod: false,
    });
    desktop.change(Change::Animations(false));
    let mut send = |event| desktop.handle(event, Duration::ZERO);
    send(Event::Resized(Size { w: 1000, h: 600 }));
    // The second floats, then the focus goes back to the strip.
    for (held, code) in [(LOGO, key::V), (LOGO | SHIFT, key::V)] {
        send(Event::Modifiers(held));
        send(Event::Key {
            code,
            pressed: true,
        });
        send(Event::Key {
            code,
            pressed: false,
        });
    }
    let layout = desktop.layout();
    let ws = layout.workspace(layout.current_workspace()).unwrap();
    let (tiled, float) = (ws.columns()[0].windows()[0], ws.floating()[0]);
    assert_eq!(layout.focus(), Some(tiled));
    let under = layout.placement(tiled).unwrap().rect;
    let over = layout.placement(float).unwrap().rect;
    let mut scene = Scene::default();
    desktop.compose(&mut scene, |_, _, _, _| {});
    let at = |rect: Rect| scene.elements.iter().position(|e| e.rect == rect);
    let ring = scene
        .elements
        .iter()
        .position(|e| matches!(e.content, Content::Border(_)));
    let (under, over) = (at(under).unwrap(), at(over).unwrap());
    assert!(under < over && ring.unwrap() < over, "{}", scene.dump());
}

/// Draws `window` as large as `size`, so that it takes input all over.
fn paint(server: &mut EventLoop, c: &mut TestClient, s: Shell, window: Window, size: (i32, i32)) {
    let buffer = c.painted(s.graphics, size, 0xff);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
}

/// The surface the pointer is on after moving just inside `rect`'s corner.
fn pointed(server: &mut EventLoop, c: &mut TestClient, rect: Rect) -> Option<u32> {
    let (x, y) = (rect.loc.x + 10, rect.loc.y + 10);
    server.input(Input::Backend(Event::Pointer { x, y }));
    c.roundtrip(server);
    c.seen.iter().rev().find_map(|seen| match seen {
        Seen::Pointed { surface, .. } => Some(*surface),
        _ => None,
    })
}

#[test]
fn accepts_the_pointer_entering_the_float_on_top_and_not_what_is_under_it() {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    let parent = open(&mut server, &mut c, s);
    let under = placed(&server)[0].1.rect;
    paint(&mut server, &mut c, s, parent, (under.size.w, under.size.h));
    let large = dialog(&mut server, &mut c, s, parent);
    paint(&mut server, &mut c, s, large, (400, 300));
    let small = open_as(&mut server, &mut c, s, (200, 150), |c, w| {
        c.send(|out| xdg_toplevel::req::set_parent(out, w.toplevel, Some(parent.toplevel)));
    });
    paint(&mut server, &mut c, s, small, (200, 150));
    let [wide, narrow] = floats(&server)[..] else {
        panic!("{}", server.desktop().layout().dump());
    };
    assert_eq!(pointed(&mut server, &mut c, narrow), Some(small.surface));
    // Beside the small one, the large one is entered and comes on top.
    assert_eq!(pointed(&mut server, &mut c, wide), Some(large.surface));
    assert_eq!(pointed(&mut server, &mut c, narrow), Some(large.surface));
}

#[test]
fn rejects_a_float_hidden_under_fullscreen_as_a_wait_for_a_frame() {
    let (mut server, mut c, s) = setup();
    open(&mut server, &mut c, s);
    let second = open(&mut server, &mut c, s);
    chord(&mut server, key::V);
    chord_with(&mut server, LOGO | SHIFT, key::V);
    chord_with(&mut server, LOGO | SHIFT, key::F);
    c.roundtrip(&mut server);
    c.frame(second.surface);
    c.commit(second.surface);
    c.roundtrip(&mut server);
    assert!(!server.wants_frames(0));
    // Back in sight, it is answered again.
    chord_with(&mut server, LOGO | SHIFT, key::F);
    assert!(server.wants_frames(0));
}

#[test]
fn rejects_a_late_frame_of_the_tiled_size_as_a_float_resizing_itself() {
    let (mut server, mut c, s) = setup();
    open(&mut server, &mut c, s);
    let window = open(&mut server, &mut c, s);
    c.acknowledge(window.xdg);
    let tiled = c.told(window).0;
    geometry(&mut c, window, tiled);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    chord(&mut server, key::V);
    c.roundtrip(&mut server);
    let float = c.told(window).0;
    assert_ne!(float, tiled);
    c.acknowledge(window.xdg);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    let size = floats(&server)[0].size;
    assert_eq!((size.w, size.h), float);
    // Its answer, a little short as a terminal's cells make it, is its size.
    geometry(&mut c, window, (float.0 - 4, float.1 - 7));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    let size = floats(&server)[0].size;
    assert_eq!((size.w, size.h), (float.0 - 4, float.1 - 7));
}

#[test]
fn rejects_a_size_without_bounds_from_a_float() {
    let (mut server, mut c, s) = setup();
    let parent = open(&mut server, &mut c, s);
    let window = dialog(&mut server, &mut c, s, parent);
    c.acknowledge(window.xdg);
    c.send(|out| xdg_toplevel::req::set_min_size(out, window.toplevel, i32::MAX, i32::MAX));
    geometry(&mut c, window, (i32::MAX, i32::MAX));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    for code in [key::EQUAL, key::R, key::MINUS] {
        chord(&mut server, code);
    }
    c.roundtrip(&mut server);
    assert!(floats(&server)[0].size.w <= 1 << 16);
}

/// The surface the pointer is on after moving to `(x, y)`.
fn on(server: &mut EventLoop, c: &mut TestClient, (x, y): (i32, i32)) -> Option<u32> {
    server.input(Input::Backend(Event::Pointer { x, y }));
    c.roundtrip(server);
    let changes = c.seen.iter().rev().find_map(|seen| match seen {
        Seen::Pointed { surface, .. } => Some(Some(*surface)),
        Seen::Unpointed(_) => Some(None),
        _ => None,
    });
    changes.flatten()
}

/// GTK draws its shadow and resize handles around the window.
#[test]
fn accepts_the_pointer_on_what_a_float_drew_around_its_window() {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    let tile = open(&mut server, &mut c, s);
    let under = placed(&server)[0].1.rect;
    paint(&mut server, &mut c, s, tile, (under.size.w, under.size.h));
    let float = dialog(&mut server, &mut c, s, tile);
    c.send(|out| xdg_surface::req::set_window_geometry(out, float.xdg, 10, 10, 400, 300));
    paint(&mut server, &mut c, s, float, (420, 320));
    let rect = floats(&server)[0];
    let beside = (rect.loc.x - 5, rect.loc.y + 50);
    assert_eq!(on(&mut server, &mut c, beside), Some(float.surface));
    // Its own handles are there: a press is not xic's to resize it with.
    let press = |pressed| {
        let code = 0x110;
        Input::Backend(Event::Button { code, pressed })
    };
    server.input(press(true));
    on(&mut server, &mut c, (beside.0 - 40, beside.1));
    server.input(press(false));
    assert_eq!(floats(&server)[0], rect);
    let past = (rect.loc.x - 15, rect.loc.y + 50);
    assert_eq!(on(&mut server, &mut c, past), Some(tile.surface));
}

/// The geometry belongs to the picture committed with it: shown with the one
/// before, the window would jump.
#[test]
fn a_new_geometry_waits_for_its_commit() {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    let tile = open(&mut server, &mut c, s);
    let under = placed(&server)[0].1.rect;
    paint(&mut server, &mut c, s, tile, (under.size.w, under.size.h));
    let float = dialog(&mut server, &mut c, s, tile);
    paint(&mut server, &mut c, s, float, (420, 320));
    let rect = floats(&server)[0];
    let beside = (rect.loc.x - 5, rect.loc.y + 50);
    c.send(|out| xdg_surface::req::set_window_geometry(out, float.xdg, 10, 10, 400, 300));
    // Until then the border is there, over the tile.
    assert_eq!(on(&mut server, &mut c, beside), None);
    c.commit(float.surface);
    c.roundtrip(&mut server);
    assert_eq!(on(&mut server, &mut c, beside), Some(float.surface));
}

#[test]
fn new_size_limits_wait_for_their_commit() {
    let (mut server, mut c, s) = setup();
    let parent = open(&mut server, &mut c, s);
    let window = dialog(&mut server, &mut c, s, parent);
    // One of one size does not grow.
    fixed(&mut c, window);
    c.roundtrip(&mut server);
    chord(&mut server, key::EQUAL);
    assert!(floats(&server)[0].size.w > 400);
    c.commit(window.surface);
    c.roundtrip(&mut server);
    chord(&mut server, key::EQUAL);
    assert_eq!(floats(&server)[0].size.w, 400);
}

/// A tile's neighbours and gaps are not its to take.
#[test]
fn rejects_the_pointer_on_what_a_tile_drew_around_its_window() {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    let tile = open(&mut server, &mut c, s);
    let rect = placed(&server)[0].1.rect;
    let (w, h) = (rect.size.w, rect.size.h);
    c.send(|out| xdg_surface::req::set_window_geometry(out, tile.xdg, 10, 10, w, h));
    paint(&mut server, &mut c, s, tile, (w + 20, h + 20));
    let beside = (rect.loc.x - 5, rect.loc.y + 50);
    assert_eq!(on(&mut server, &mut c, beside), None);
}

/// The overview takes the clicks over its monitor, also of a pointer that has
/// not moved since it was over a float's shadow.
#[test]
fn the_overview_takes_a_click_where_a_float_had_drawn() {
    let (mut server, mut c, s) = setup();
    c.pointer(s);
    let tile = open(&mut server, &mut c, s);
    let under = placed(&server)[0].1.rect;
    paint(&mut server, &mut c, s, tile, (under.size.w, under.size.h));
    let float = dialog(&mut server, &mut c, s, tile);
    c.send(|out| xdg_surface::req::set_window_geometry(out, float.xdg, 10, 10, 400, 300));
    paint(&mut server, &mut c, s, float, (420, 320));
    let rect = floats(&server)[0];
    let beside = (rect.loc.x - 5, rect.loc.y + 50);
    assert_eq!(on(&mut server, &mut c, beside), Some(float.surface));
    server.input(Input::Backend(Event::Modifiers(LOGO)));
    for pressed in [true, false] {
        server.input(Input::Backend(Event::Key { code: 15, pressed }));
    }
    server.input(Input::Backend(Event::Modifiers(0)));
    for pressed in [true, false] {
        let code = 0x110;
        server.input(Input::Backend(Event::Button { code, pressed }));
    }
    c.roundtrip(&mut server);
    assert!(!server.desktop().layout().overview_open());
}
