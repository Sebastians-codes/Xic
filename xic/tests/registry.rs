//! `wl_display`, `wl_registry`, `wl_callback` and `wl_fixes`, end to end:
//! binding globals, object lifetimes and who sees what.

mod client;

use client::{Scenario, Seen};
use wire::proto::{Iface, wl_display, wl_fixes};
use xic::backend::Event;
use xic::event_loop::Input;
use xic::handlers;
use xic::server::{Global, Settings};

/// A public and a privileged global; the second exists only in this test.
const GATED: &[Global] = &[
    Global {
        iface: Iface::WlFixes,
        version: 1,
        privileged: false,
        enabled: true,
        bind: handlers::wl_fixes::bind,
    },
    Global {
        iface: Iface::WlCompositor,
        version: 1,
        privileged: true,
        enabled: true,
        bind: handlers::wl_fixes::bind,
    },
];

fn gated() -> Settings {
    Settings {
        globals: GATED,
        ..Settings::default()
    }
}

#[test]
fn a_client_binds_a_global_and_keeps_working() {
    Scenario::new()
        .client("a")
        .expect_global("wl_fixes")
        .bind("wl_fixes")
        .expect_alive();
}

#[test]
fn sync_answers_done_and_then_frees_the_callback_id() {
    Scenario::new()
        .client("a")
        .run(|c| {
            c.seen.clear();
            let first = c.sync();
            let second = c.sync();
            assert_ne!(first, second);
        })
        .check(|c| {
            let [
                Seen::Done(a),
                Seen::Deleted(b),
                Seen::Done(x),
                Seen::Deleted(y),
            ] = c.seen[..]
            else {
                panic!("{:?}", c.seen);
            };
            assert_eq!((a, x), (b, y));
        });
}

#[test]
fn destroyed_objects_get_delete_id_and_their_ids_are_reused() {
    let mut fixes = 0;
    let mut registry = 0;
    let mut scenario = Scenario::new()
        .client("a")
        .run(|c| {
            let (name, _) = c.global("wl_fixes").unwrap();
            fixes = c.bind(name, "wl_fixes", 1);
            registry = c.registry;
        })
        .run(|c| c.send(|out| wl_fixes::req::destroy_registry(out, fixes, registry)))
        .run(|c| c.destroy_fixes(fixes));
    scenario = scenario.expect_deleted(registry).expect_deleted(fixes);
    // Last freed, first reused, and the server accepts both again.
    assert_eq!(scenario.next_id(Iface::WlCallback), fixes);
    scenario = scenario.run(|c| {
        assert_eq!(c.get_registry(), registry);
    });
    scenario.expect_global("wl_fixes");
}

#[test]
fn destroying_something_else_as_a_registry_is_an_error() {
    Scenario::new()
        .client("a")
        .run(|c| {
            let (name, _) = c.global("wl_fixes").unwrap();
            let fixes = c.bind(name, "wl_fixes", 1);
            c.send(|out| wl_fixes::req::destroy_registry(out, fixes, fixes));
        })
        .expect_error(wl_display::error::INVALID_OBJECT);
}

#[test]
fn an_untrusted_client_does_not_see_a_privileged_global() {
    Scenario::with(gated())
        .client("a")
        .expect_global("wl_fixes")
        .expect_no_global("wl_compositor");
}

#[test]
fn an_untrusted_client_cannot_bind_it_by_guessing_the_name() {
    Scenario::with(gated())
        .client("a")
        .run(|c| {
            c.bind(2, "wl_compositor", 1);
        })
        .expect_error(wl_display::error::INVALID_OBJECT);
}

#[test]
fn a_client_on_a_socket_of_xics_making_sees_and_binds_it() {
    Scenario::with(gated())
        .trusted_client("a")
        .bind("wl_compositor")
        .expect_alive();
}

#[test]
fn bad_binds_are_errors() {
    for (name, interface, version) in [
        (0, "wl_fixes", 1),
        (9, "wl_fixes", 1),
        (1, "wl_seat", 1),
        (1, "wl_fixes", 0),
        (1, "wl_fixes", 2),
    ] {
        Scenario::new()
            .client("a")
            .run(|c| {
                c.bind(name, interface, version);
            })
            .expect_error(wl_display::error::INVALID_OBJECT);
    }
}

/// So that a new global renames no output, and older recordings keep their
/// binds.
#[test]
fn an_outputs_name_stays_whatever_the_table_of_globals_holds() {
    let named = |settings| {
        let size = layout::Size { w: 800, h: 600 };
        let screen = Input::Backend(Event::Resized(size));
        let mut s = Scenario::with(settings).input(screen).client("a");
        s.make(|_, c| c.global("wl_output").expect("a monitor").0)
    };
    assert_eq!(named(gated()), named(Settings::default()));
}
