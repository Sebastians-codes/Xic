//! The settings over xic's shell protocol: the same as `xic set` has.

mod client;

use client::{Seen, TestClient, screen};
use wire::proto::xic_shell_v1::req;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

struct Bar {
    c: TestClient,
    id: u32,
}

fn bar(server: &mut EventLoop) -> Bar {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let id = c.bound("xic_shell_v1");
    c.roundtrip(server);
    Bar { c, id }
}

/// The settings told since last asked, as "name value", and refusals.
fn told(server: &mut EventLoop, b: &mut Bar) -> Vec<String> {
    b.c.roundtrip(server);
    let all = std::mem::take(&mut b.c.seen);
    let told = all.into_iter().filter_map(|s| match s {
        Seen::Setting { name, value, .. } => Some(format!("{name} {value}")),
        Seen::SetRefused(why) => Some(why),
        _ => None,
    });
    told.collect()
}

fn set(server: &mut EventLoop, b: &mut Bar, name: &str, value: &str) -> Vec<String> {
    let id = b.id;
    b.c.send(|out| req::set(out, id, name, value));
    told(server, b)
}

#[test]
fn binding_tells_every_setting_xic_set_lists_each_with_a_shape() {
    let mut server = screen();
    let mut b = bar(&mut server);
    let shapes: Vec<_> =
        b.c.seen
            .iter()
            .filter_map(|s| match s {
                Seen::Setting { shape, .. } => Some(shape.split(' ').next().unwrap().to_owned()),
                _ => None,
            })
            .collect();
    let listed = server.desktop().settings();
    let names: Vec<String> = listed
        .lines()
        .map(|l| l.split("    (").next().unwrap().to_owned())
        .collect();
    assert_eq!(told(&mut server, &mut b), names);
    assert_eq!(shapes.len(), names.len());
    let known = ["number", "choice", "colour", "text"];
    assert!(
        shapes.iter().all(|s| known.contains(&s.as_str())),
        "{shapes:?}"
    );
}

#[test]
fn what_is_set_by_anyone_is_told_alone() {
    let mut server = screen();
    let mut b = bar(&mut server);
    told(&mut server, &mut b);
    assert_eq!(set(&mut server, &mut b, "gaps", "12"), ["gaps 12"]);
    assert_eq!(server.desktop().layout().config().gaps, 12);
    // Over the control socket, or a bind: told all the same.
    server.input(Input::Set {
        key: "scale".into(),
        value: "2".into(),
    });
    assert_eq!(told(&mut server, &mut b), ["scale 2"]);
    // Nothing changed: nothing told.
    assert!(set(&mut server, &mut b, "gaps", "12").is_empty());
}

/// The values and the defaults told since last asked, each "name value".
fn values_and_defaults(server: &mut EventLoop, b: &mut Bar) -> (Vec<String>, Vec<String>) {
    b.c.roundtrip(server);
    let (mut values, mut defaults) = (Vec::new(), Vec::new());
    for seen in std::mem::take(&mut b.c.seen) {
        match seen {
            Seen::Setting { name, value, .. } => values.push(format!("{name} {value}")),
            Seen::SettingDefault { name, value } => defaults.push(format!("{name} {value}")),
            _ => {}
        }
    }
    (values, defaults)
}

#[test]
fn a_run_starts_with_every_setting_at_the_default_it_tells() {
    let mut server = screen();
    server.start_look();
    let mut b = bar(&mut server);
    let (values, defaults) = values_and_defaults(&mut server, &mut b);
    assert!(!values.is_empty());
    assert_eq!(values, defaults);
    // A change tells the value alone: the default stays what it was.
    let id = b.id;
    b.c.send(|out| req::set(out, id, "gaps", "12"));
    let (values, defaults) = values_and_defaults(&mut server, &mut b);
    assert_eq!(values, ["gaps 12"]);
    assert!(defaults.is_empty(), "{defaults:?}");
    // A shell that binds later hears the default, not the change.
    let mut later = bar(&mut server);
    let (values, defaults) = values_and_defaults(&mut server, &mut later);
    assert!(values.contains(&"gaps 12".to_owned()));
    assert!(defaults.contains(&"gaps 8".to_owned()), "{defaults:?}");
}

#[test]
fn a_shell_older_than_the_defaults_hears_none() {
    let mut server = screen();
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let (global, _) = c.global("xic_shell_v1").unwrap();
    let id = c.bind(global, "xic_shell_v1", 4);
    let mut b = Bar { c, id };
    let (values, defaults) = values_and_defaults(&mut server, &mut b);
    assert!(!values.is_empty() && defaults.is_empty());
}

#[test]
fn what_means_nothing_is_refused_with_the_reason() {
    let mut server = screen();
    let mut b = bar(&mut server);
    told(&mut server, &mut b);
    assert_eq!(
        set(&mut server, &mut b, "gaps", "wide"),
        ["gaps: gaps takes pixels, 0 to 256, not \"wide\""]
    );
    let unknown = set(&mut server, &mut b, "bell", "on");
    assert!(unknown[0].contains("unknown setting"), "{unknown:?}");
}

#[test]
fn a_locked_session_is_not_set() {
    let mut server = screen();
    let mut b = bar(&mut server);
    told(&mut server, &mut b);
    let mut locker = TestClient::connect_trusted(&mut server);
    locker.get_registry();
    locker.roundtrip(&mut server);
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.roundtrip(&mut server);
    assert!(set(&mut server, &mut b, "gaps", "12").is_empty());
    assert_eq!(server.desktop().layout().config().gaps, 4);
}

#[test]
fn without_focus_following_the_mouse_a_click_gives_it() {
    let mut server = screen();
    let mut b = bar(&mut server);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    c.open_window(&mut server, s);
    c.open_window(&mut server, s);
    set(&mut server, &mut b, "focus-follows-mouse", "off");
    let first = server.desktop().client_windows().next().unwrap().1;
    let focus = server.desktop().layout().focus();
    let (x, y) = (first.loc.x + 10, first.loc.y + 10);
    server.input(Input::Backend(Event::Pointer { x, y }));
    assert_eq!(server.desktop().layout().focus(), focus, "moving gave it");
    for pressed in [true, false] {
        let code = 0x110;
        server.input(Input::Backend(Event::Button { code, pressed }));
    }
    assert_ne!(server.desktop().layout().focus(), focus);
}

#[test]
fn a_shell_older_than_the_settings_hears_none() {
    let mut server = screen();
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let (global, _) = c.global("xic_shell_v1").unwrap();
    let id = c.bind(global, "xic_shell_v1", 2);
    let mut b = Bar { c, id };
    assert!(told(&mut server, &mut b).is_empty());
}
