//! A tool that is not offered the clipboard without a window (`wl-copy`) opens
//! one for the moment it takes to have the focus: nothing else moves for it.

mod client;

use client::{Shell, TestClient, Window, screen};
use layout::{Rect, WindowId, WorkspaceId};
use std::time::Duration;
use wire::proto::xdg_toplevel::{self, state};
use wire::proto::{wl_surface, xdg_surface};

use xic::config;
use xic::event_loop::EventLoop;
use xic::render::scene::{Content, Element};

fn open(server: &mut EventLoop, c: &mut TestClient, s: Shell, name: &str) -> Window {
    let window = c.unmapped(s);
    c.send(|out| xdg_toplevel::req::set_app_id(out, window.toplevel, name));
    c.commit(window.surface);
    c.pump(server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(server);
    window
}

fn close(server: &mut EventLoop, c: &mut TestClient, window: Window) {
    c.send(|out| xdg_toplevel::req::destroy(out, window.toplevel));
    c.send(|out| xdg_surface::req::destroy(out, window.xdg));
    c.send(|out| wl_surface::req::destroy(out, window.surface));
    c.roundtrip(server);
}

/// The windows in the strip and where each is to be, and what is seen on the
/// screen now.
type Desk = (Vec<(WindowId, Rect)>, Vec<Rect>);

fn desk(server: &mut EventLoop) -> Desk {
    let layout = server.desktop().layout();
    let tiled = layout.workspace(WorkspaceId(0)).unwrap().columns().iter();
    let tiled = tiled.flat_map(|c| c.windows()).copied();
    let placed = tiled
        .map(|w| (w, layout.placement(w).unwrap().rect))
        .collect();
    let seen = server.with_pixels(|scene, _| {
        let surface = |e: &&Element| matches!(e.content, Content::Surface(_));
        let seen = scene.elements.iter().filter(surface);
        seen.map(|e| e.rect).collect()
    });
    (placed, seen)
}

#[test]
fn accepts_text_copied_by_a_tool_with_no_other_window_moving() {
    let mut server = screen();
    server.use_rules(config::RULES);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.roundtrip(&mut server);
    let windows = ["first", "second"].map(|name| open(&mut server, &mut c, s, name));
    server.advance(Duration::from_secs(5));
    let (before, had) = (desk(&mut server), server.desktop().layout().focus());
    assert_eq!((before.0.len(), before.1.len()), (2, 2));

    let tool = open(&mut server, &mut c, s, "io.github.bugaevc.wl-clipboard");
    assert!(c.has_state(tool, state::ACTIVATED), "it needs the focus");
    for _ in 0..20 {
        let (tiled, seen) = desk(&mut server);
        assert_eq!(tiled, before.0, "while it is open");
        assert!(before.1.iter().all(|r| seen.contains(r)), "{seen:?}");
        server.advance(Duration::from_millis(16));
    }
    close(&mut server, &mut c, tool);
    assert_eq!(server.desktop().layout().focus(), had);
    assert!(c.has_state(windows[1], state::ACTIVATED));
    for _ in 0..20 {
        assert_eq!(desk(&mut server), before, "once it is gone");
        server.advance(Duration::from_millis(16));
    }
}
