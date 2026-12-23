//! `xdg-foreign`: a window of one client as the parent of another's, as a
//! portal's file chooser has it, and what becomes of it when either goes.

mod client;

use client::{Seen, Shell, TestClient, Window, screen};
use layout::Rect;
use wire::proto::xdg_toplevel::state;
use wire::proto::{
    Iface, wl_display, xdg_surface, xdg_toplevel, zxdg_exported_v2, zxdg_exporter_v1,
    zxdg_exporter_v2, zxdg_imported_v1, zxdg_imported_v2, zxdg_importer_v1, zxdg_importer_v2,
};
use xic::event_loop::{EventLoop, Input};
use xic::server::MOST_FOREIGN;

struct Side {
    c: TestClient,
    s: Shell,
}

impl Side {
    fn new(server: &mut EventLoop) -> Self {
        let mut c = TestClient::connect(server);
        c.get_registry();
        c.roundtrip(server);
        let s = c.shell();
        c.roundtrip(server);
        Side { c, s }
    }

    /// Exports a surface in this version of the protocol.
    fn export(&mut self, server: &mut EventLoop, version: u32, surface: u32) -> u32 {
        server.input(Input::Entropy([self.c.seen.len() as u8; 16]));
        let c = &mut self.c;
        let id = match version {
            1 => {
                let from = c.bound("zxdg_exporter_v1");
                let id = c.new_object(Iface::ZxdgExportedV1);
                c.send(|out| zxdg_exporter_v1::req::export(out, from, id, surface));
                id
            }
            _ => {
                let from = c.bound("zxdg_exporter_v2");
                let id = c.new_object(Iface::ZxdgExportedV2);
                c.send(|out| zxdg_exporter_v2::req::export_toplevel(out, from, id, surface));
                id
            }
        };
        c.pump(server);
        id
    }

    fn handle(&self) -> String {
        let told = self.c.seen.iter().rev().find_map(|e| match e {
            Seen::Handle(handle) => Some(handle.clone()),
            _ => None,
        });
        told.expect("a handle")
    }

    fn import(&mut self, server: &mut EventLoop, version: u32, handle: &str) -> u32 {
        let c = &mut self.c;
        let id = match version {
            1 => {
                let from = c.bound("zxdg_importer_v1");
                let id = c.new_object(Iface::ZxdgImportedV1);
                c.send(|out| zxdg_importer_v1::req::import(out, from, id, handle));
                id
            }
            _ => {
                let from = c.bound("zxdg_importer_v2");
                let id = c.new_object(Iface::ZxdgImportedV2);
                c.send(|out| zxdg_importer_v2::req::import_toplevel(out, from, id, handle));
                id
            }
        };
        c.pump(server);
        id
    }

    /// Opens a window 400 by 300 whose parent is what was imported.
    fn dialog(&mut self, server: &mut EventLoop, version: u32, import: u32) -> Window {
        let (c, s) = (&mut self.c, self.s);
        let window = c.unmapped(s);
        c.send(|out| match version {
            1 => zxdg_imported_v1::req::set_parent_of(out, import, window.surface),
            _ => zxdg_imported_v2::req::set_parent_of(out, import, window.surface),
        });
        c.commit(window.surface);
        c.pump(server);
        c.acknowledge(window.xdg);
        c.send(|out| xdg_surface::req::set_window_geometry(out, window.xdg, 0, 0, 400, 300));
        let buffer = c.buffer(s.graphics);
        c.attach(window.surface, Some(buffer));
        c.commit(window.surface);
        c.roundtrip(server);
        window
    }

    fn is_told_gone(&mut self, server: &mut EventLoop, import: u32) -> bool {
        self.c.roundtrip(server);
        assert_eq!(self.c.error(), None);
        self.c.seen.contains(&Seen::ForeignGone(import))
    }
}

/// An app with a window, exported, and a portal that imported it.
fn setup(version: u32) -> (EventLoop, Side, Side, Window, [u32; 2]) {
    let mut server = screen();
    let mut app = Side::new(&mut server);
    let window = app.c.open_window(&mut server, app.s);
    app.c.roundtrip(&mut server);
    let exported = app.export(&mut server, version, window.surface);
    let mut portal = Side::new(&mut server);
    let imported = portal.import(&mut server, version, &app.handle());
    (server, app, portal, window, [exported, imported])
}

/// The tiled windows and the floating ones.
fn rects(server: &EventLoop) -> [Vec<Rect>; 2] {
    let layout = server.desktop().layout();
    let ws = layout.workspace(layout.current_workspace()).unwrap();
    let rect = |w| layout.placement(w).unwrap().rect;
    let tiled = ws.columns().iter().flat_map(|c| c.windows());
    [
        tiled.map(|&w| rect(w)).collect(),
        ws.floating().iter().map(|&w| rect(w)).collect(),
    ]
}

#[test]
fn accepts_a_dialog_floating_over_the_window_of_another_client() {
    for version in [1, 2] {
        let (mut server, _app, mut portal, _, [_, imported]) = setup(version);
        portal.dialog(&mut server, version, imported);
        let [tiled, floating] = rects(&server);
        let ([under], [over]) = (&tiled[..], &floating[..]) else {
            panic!("{}", server.desktop().layout().dump());
        };
        assert_eq!((over.size.w, over.size.h), (400, 300));
        assert_eq!(over.loc.x, under.loc.x + (under.size.w - 400) / 2);
        assert!(!portal.is_told_gone(&mut server, imported));
    }
}

/// As GTK does it: the first commit first, then the parent.
#[test]
fn accepts_a_parent_named_after_the_first_commit_and_takes_the_tiles_size_back() {
    for version in [1, 2] {
        let (mut server, _app, mut portal, _, [_, imported]) = setup(version);
        let (c, s) = (&mut portal.c, portal.s);
        let window = c.unmapped(s);
        c.commit(window.surface);
        c.pump(&mut server);
        assert!(c.has_state(window, state::TILED_LEFT));
        c.send(|out| match version {
            1 => zxdg_imported_v1::req::set_parent_of(out, imported, window.surface),
            _ => zxdg_imported_v2::req::set_parent_of(out, imported, window.surface),
        });
        c.pump(&mut server);
        assert_eq!(c.told(window).0, (0, 0));
        assert!(!c.has_state(window, state::TILED_LEFT));
    }
}

#[test]
fn both_versions_take_each_others_handles() {
    let (mut server, app, mut portal, ..) = setup(1);
    let imported = portal.import(&mut server, 2, &app.handle());
    portal.dialog(&mut server, 2, imported);
    assert_eq!(rects(&server)[1].len(), 1);
}

#[test]
fn a_handle_nobody_gave_is_told_to_be_gone_and_makes_no_dialog() {
    for version in [1, 2] {
        let (mut server, _app, mut portal, ..) = setup(version);
        let imported = portal.import(&mut server, version, "xic-guess");
        assert!(portal.is_told_gone(&mut server, imported));
        portal.dialog(&mut server, version, imported);
        assert_eq!(rects(&server).map(|r| r.len()), [2, 0]);
    }
}

#[test]
fn an_export_ends_with_its_object_its_window_and_its_client() {
    type End = fn(&mut EventLoop, Side, Window, u32) -> Option<Side>;
    let ends: [End; 3] = [
        |server, mut app, _, exported| {
            app.c
                .send(|out| zxdg_exported_v2::req::destroy(out, exported));
            app.c.roundtrip(server);
            Some(app)
        },
        |server, mut app, window, _| {
            app.c
                .send(|out| xdg_toplevel::req::destroy(out, window.toplevel));
            app.c.roundtrip(server);
            Some(app)
        },
        |_, _, _, _| None,
    ];
    for end in ends {
        let (mut server, app, mut portal, window, [exported, imported]) = setup(2);
        let handle = app.handle();
        let app = end(&mut server, app, window, exported);
        assert!(portal.is_told_gone(&mut server, imported));
        assert!(app.is_none_or(|a| a.c.error().is_none()));
        // What is left of it names nothing, and nor does the handle.
        portal.dialog(&mut server, 2, imported);
        assert!(rects(&server)[1].is_empty());
        let again = portal.import(&mut server, 2, &handle);
        assert!(portal.is_told_gone(&mut server, again));
    }
}

#[test]
fn a_dialog_stays_when_its_foreign_parent_leaves() {
    let (mut server, app, mut portal, _, [_, imported]) = setup(2);
    portal.dialog(&mut server, 2, imported);
    drop(app);
    assert!(portal.is_told_gone(&mut server, imported));
    assert_eq!(rects(&server).map(|r| r.len()), [0, 1]);
}

#[test]
fn an_importer_that_leaves_first_is_no_matter_to_the_app() {
    let (mut server, mut app, mut portal, _, [exported, imported]) = setup(2);
    portal.dialog(&mut server, 2, imported);
    drop(portal);
    app.c.roundtrip(&mut server);
    app.c
        .send(|out| zxdg_exported_v2::req::destroy(out, exported));
    app.c.roundtrip(&mut server);
    assert_eq!(app.c.error(), None);
    assert_eq!(rects(&server).map(|r| r.len()), [1, 0]);
}

#[test]
fn a_parent_given_up_before_the_window_shows_is_none() {
    let (mut server, _app, mut portal, _, [_, imported]) = setup(2);
    let window = portal.c.unmapped(portal.s);
    let c = &mut portal.c;
    c.send(|out| zxdg_imported_v2::req::set_parent_of(out, imported, window.surface));
    c.send(|out| zxdg_imported_v2::req::destroy(out, imported));
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(portal.s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(rects(&server).map(|r| r.len()), [2, 0]);
}

#[test]
fn rejects_exporting_and_parenting_what_is_no_toplevel() {
    let codes = [
        (1, wl_display::error::INVALID_OBJECT),
        (2, zxdg_exporter_v2::error::INVALID_SURFACE),
    ];
    for (version, code) in codes {
        let (mut server, mut app, mut portal, _, [_, imported]) = setup(version);
        let bare = app.c.surface(app.s.graphics);
        app.export(&mut server, version, bare);
        assert_eq!(app.c.error().map(|e| e.1), Some(code));
        let c = &mut portal.c;
        let bare = c.surface(portal.s.graphics);
        c.send(|out| match version {
            1 => zxdg_imported_v1::req::set_parent_of(out, imported, bare),
            _ => zxdg_imported_v2::req::set_parent_of(out, imported, bare),
        });
        c.pump(&mut server);
        assert_eq!(c.error().map(|e| e.1), Some(code));
    }
}

#[test]
fn accepts_as_many_handles_as_a_client_may_have_and_rejects_one_more() {
    let code = Some(wl_display::error::NO_MEMORY);
    let (mut server, mut app, mut portal, window, _) = setup(2);
    let handle = app.handle();
    for _ in 1..MOST_FOREIGN {
        app.export(&mut server, 2, window.surface);
        portal.import(&mut server, 2, &handle);
    }
    assert_eq!((app.c.error(), portal.c.error()), (None, None));
    portal.import(&mut server, 2, &handle);
    assert_eq!(portal.c.error().map(|e| e.1), code);
    app.export(&mut server, 2, window.surface);
    assert_eq!(app.c.error().map(|e| e.1), code);
    assert_eq!(server.server().clients().count(), 0);
}

#[test]
fn a_window_that_names_itself_has_no_parent() {
    let mut server = screen();
    let mut app = Side::new(&mut server);
    let window = app.c.unmapped(app.s);
    app.export(&mut server, 2, window.surface);
    let imported = app.import(&mut server, 2, &app.handle());
    let (c, s) = (&mut app.c, app.s);
    c.send(|out| zxdg_imported_v2::req::set_parent_of(out, imported, window.surface));
    c.commit(window.surface);
    c.pump(&mut server);
    c.acknowledge(window.xdg);
    let buffer = c.buffer(s.graphics);
    c.attach(window.surface, Some(buffer));
    c.commit(window.surface);
    c.roundtrip(&mut server);
    assert_eq!(c.error(), None);
    assert_eq!(rects(&server).map(|r| r.len()), [1, 0]);
}
