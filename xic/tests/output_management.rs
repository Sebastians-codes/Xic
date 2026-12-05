//! `wlr-output-management`: the monitor as tools that arrange monitors see
//! it. Only its scale can be set while xic runs in a window.

mod client;

use client::{Seen, TestClient, screen};
use layout::Size;
use wire::codec::Fixed;
use wire::proto::{
    Iface, zwlr_output_configuration_head_v1 as chosen, zwlr_output_configuration_v1 as config,
    zwlr_output_manager_v1 as manager,
};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};

/// Something asked of the head of a configuration.
type Ask = fn(&mut TestClient, u32);

struct Tool {
    c: TestClient,
    id: u32,
    head: u32,
}

/// What it heard since last asked of the head, its modes and judgements.
fn heard(server: &mut EventLoop, t: &mut Tool) -> Vec<Seen> {
    t.c.roundtrip(server);
    let told = |s: &Seen| {
        matches!(
            s,
            Seen::Head(..)
                | Seen::HeadGone(_)
                | Seen::CurrentMode(_)
                | Seen::ModeSize(..)
                | Seen::Judged(_)
                | Seen::Arranged(_)
                | Seen::Finished(_)
        )
    };
    std::mem::take(&mut t.c.seen)
        .into_iter()
        .filter(told)
        .collect()
}

fn serial(seen: &[Seen]) -> u32 {
    let found = seen.iter().rev().find_map(|s| match s {
        Seen::Arranged(serial) => Some(*serial),
        _ => None,
    });
    found.expect("done")
}

fn tool(server: &mut EventLoop) -> (Tool, Vec<Seen>) {
    let mut c = TestClient::connect_trusted(server);
    c.get_registry();
    c.roundtrip(server);
    let id = c.bound("zwlr_output_manager_v1");
    c.roundtrip(server);
    let head = c.introduced(Iface::ZwlrOutputHeadV1);
    let mut t = Tool { c, id, head };
    let all = heard(server, &mut t);
    (t, all)
}

fn said(head: u32, what: &'static str, value: &str) -> Seen {
    Seen::Head(head, what, value.into())
}

#[test]
fn only_a_program_xic_started_is_offered_the_monitors() {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    assert!(c.global("zwlr_output_manager_v1").is_none());
}

#[test]
fn the_head_is_told_as_it_is() {
    let mut server = screen();
    let (t, all) = tool(&mut server);
    let mode = t.c.introduced(Iface::ZwlrOutputModeV1);
    for wanted in [
        said(t.head, "name", "nested"),
        said(t.head, "enabled", "1"),
        said(t.head, "position", "0,0"),
        said(t.head, "transform", "0"),
        said(t.head, "scale", "256"),
        Seen::ModeSize(mode, (2560, 1600)),
        Seen::CurrentMode(mode),
    ] {
        assert!(all.contains(&wanted), "{wanted:?} {all:?}");
    }
}

#[test]
fn a_scale_applied_is_in_force_and_told() {
    let mut server = screen();
    let (mut t, all) = tool(&mut server);
    let (made, head) = t.c.configure_head(t.id, serial(&all), t.head);
    t.c.set_head_scale(head, 384);
    t.c.apply(made);
    let after = heard(&mut server, &mut t);
    assert_eq!(server.desktop().scale(), 180);
    assert_eq!(after[0], Seen::Judged("succeeded"));
    assert_eq!(after[1], said(t.head, "scale", "384"));
    assert_ne!(serial(&after), serial(&all));
}

#[test]
fn what_a_window_cannot_do_fails_and_changes_nothing() {
    let mut server = screen();
    let (mut t, all) = tool(&mut server);
    let now = serial(&all);
    let mode = t.c.introduced(Iface::ZwlrOutputModeV1);
    let asks: [Ask; 4] = [
        |c, head| c.send(|out| chosen::req::set_position(out, head, 10, 0)),
        |c, head| c.send(|out| chosen::req::set_transform(out, head, 1)),
        |c, head| c.send(|out| chosen::req::set_custom_mode(out, head, 800, 600, 0)),
        |c, head| c.set_head_scale(head, 1024),
    ];
    for ask in asks {
        let (made, head) = t.c.configure_head(t.id, now, t.head);
        ask(&mut t.c, head);
        t.c.apply(made);
        t.c.send(|out| config::req::destroy(out, made));
        assert_eq!(heard(&mut server, &mut t), [Seen::Judged("failed")]);
    }
    // Disabling the one monitor.
    let made = t.c.new_object(Iface::ZwlrOutputConfigurationV1);
    let (outputs, of) = (t.id, t.head);
    t.c.send(|out| manager::req::create_configuration(out, outputs, made, now));
    t.c.send(|out| config::req::disable_head(out, made, of));
    t.c.apply(made);
    assert_eq!(heard(&mut server, &mut t), [Seen::Judged("failed")]);
    // What already is can be asked for.
    let (made, head) = t.c.configure_head(t.id, now, t.head);
    t.c.send(|out| chosen::req::set_mode(out, head, mode));
    t.c.send(|out| chosen::req::set_position(out, head, 0, 0));
    t.c.send(|out| config::req::test(out, made));
    assert_eq!(heard(&mut server, &mut t), [Seen::Judged("succeeded")]);
    assert_eq!(server.desktop().scale(), 120);
}

#[test]
fn a_resized_window_is_a_new_mode_and_old_configurations_are_cancelled() {
    let mut server = screen();
    let (mut t, all) = tool(&mut server);
    let old = t.c.introduced(Iface::ZwlrOutputModeV1);
    for width in 800..900 {
        let size = Size { w: width, h: 600 };
        server.input(Input::Backend(Event::Resized(size)));
        t.c.roundtrip(&mut server);
        // A client that releases keeps up however often it changes.
        let finished: Vec<_> =
            t.c.seen
                .iter()
                .filter_map(|s| match s {
                    Seen::Finished(mode) => Some(*mode),
                    _ => None,
                })
                .collect();
        t.c.seen.retain(|s| !matches!(s, Seen::Finished(_)));
        for mode in finished {
            t.c.release_mode(mode);
        }
        t.c.roundtrip(&mut server);
    }
    let mode = t.c.introduced(Iface::ZwlrOutputModeV1);
    let after = heard(&mut server, &mut t);
    assert!(after.contains(&Seen::ModeSize(mode, (899, 600))), "{old}");
    let (made, _) = t.c.configure_head(t.id, serial(&all), t.head);
    t.c.apply(made);
    assert_eq!(heard(&mut server, &mut t), [Seen::Judged("cancelled")]);
}

#[test]
fn setting_a_property_twice_is_a_protocol_error() {
    let mut server = screen();
    let (mut t, all) = tool(&mut server);
    let (_, head) = t.c.configure_head(t.id, serial(&all), t.head);
    t.c.send(|out| chosen::req::set_scale(out, head, Fixed(256)));
    t.c.send(|out| chosen::req::set_scale(out, head, Fixed(512)));
    t.c.pump(&mut server);
    assert_eq!(t.c.error(), Some((head, chosen::error::ALREADY_SET)));
}

#[test]
fn a_locked_screen_is_not_scaled() {
    let mut server = screen();
    let (mut t, all) = tool(&mut server);
    let mut locker = TestClient::connect_trusted(&mut server);
    locker.get_registry();
    locker.roundtrip(&mut server);
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.roundtrip(&mut server);
    let (made, head) = t.c.configure_head(t.id, serial(&all), t.head);
    t.c.set_head_scale(head, 512);
    t.c.apply(made);
    assert_eq!(heard(&mut server, &mut t), [Seen::Judged("failed")]);
    assert_eq!(server.desktop().scale(), 120);
}
