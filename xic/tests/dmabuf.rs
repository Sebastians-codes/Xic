//! `zwp_linux_dmabuf_v1` over the wire, offered by a made-up renderer: the
//! feedback, buffers from params, and every refusal.

mod client;
#[path = "client/sharing.rs"]
mod sharing;

use std::os::fd::OwnedFd;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use client::{Scenario, Seen, pool_file, settle};
use sharing::{NODE, Sharing, TILED, sharing};
use wire::proto::zwp_linux_buffer_params_v1::error;
use wire::proto::{Iface, wl_buffer, zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};
use xic::backend::fence::Fake;
use xic::render::vulkan::ahead::{Ahead, Driver, Handles, Order};
use xic::surface::dmabuf::{ARGB, XRGB};

#[test]
fn without_a_renderer_for_them_there_are_no_dmabufs() {
    Scenario::new()
        .client("a")
        .expect_no_global("zwp_linux_dmabuf_v1");
}

#[test]
fn the_feedback_names_the_renderers_node_and_every_format() {
    let mut s = sharing(4);
    let feedback = s.client.new_object(Iface::ZwpLinuxDmabufFeedbackV1);
    let dmabuf = s.dmabuf;
    s.client
        .send(|out| zwp_linux_dmabuf_v1::req::get_default_feedback(out, dmabuf, feedback));
    s.roundtrip();
    for wanted in [
        Seen::Table(vec![(XRGB, 0), (ARGB, TILED)]),
        Seen::MainDevice(NODE.device()),
        Seen::Tranche(vec![0, 1]),
        Seen::FeedbackDone,
    ] {
        assert!(s.client.seen.contains(&wanted), "{:?}", s.client.seen);
    }
    assert!(
        !s.client
            .seen
            .iter()
            .any(|e| matches!(e, Seen::Modifier(..)))
    );
}

#[test]
fn an_older_client_is_told_the_modifiers_on_binding() {
    let s = sharing(3);
    assert!(s.client.seen.contains(&Seen::Modifier(ARGB, TILED)));
}

#[test]
fn a_buffer_made_at_once_is_shown_and_released_when_replaced() {
    let mut s = sharing(4);
    let params = s.params();
    s.add(params, 0, 64, 0);
    let first = s.immediately(params, (16, 16), XRGB, 0);
    let surface = s.client.surface(s.graphics);
    s.client.attach(surface, Some(first));
    s.client.commit(surface);
    s.roundtrip();
    assert!(!s.client.seen.contains(&Seen::Released(first)));
    let second = s.client.buffer(s.graphics);
    s.client.attach(surface, Some(second));
    s.client.commit(surface);
    s.roundtrip();
    assert!(s.client.seen.contains(&Seen::Released(first)));
    s.client.send(|out| wl_buffer::req::destroy(out, first));
    s.roundtrip();
}

#[test]
fn a_buffer_asked_for_gets_the_servers_name() {
    let mut s = sharing(4);
    let params = s.params();
    s.add(params, 0, 64, TILED);
    s.client
        .send(|out| zwp_linux_buffer_params_v1::req::create(out, params, 16, 16, ARGB, 0));
    s.roundtrip();
    let made = s.client.seen.iter().find_map(|e| match e {
        Seen::Made(buffer) => Some(*buffer),
        _ => None,
    });
    let buffer = made.expect("created");
    let surface = s.client.surface(s.graphics);
    s.client.attach(surface, Some(buffer));
    s.client.commit(surface);
    s.client.send(|out| wl_buffer::req::destroy(out, buffer));
    s.roundtrip();
}

/// A buffer whose writer is not done, attached and committed with a sync
/// behind it.
fn commit_unfinished(s: &mut Sharing, fences: &Fake) -> (OwnedFd, u32) {
    let file = pool_file(1024);
    fences.start(&file).unwrap();
    let params = s.params();
    s.plane(params, 0, file.try_clone().unwrap(), 64, 0);
    let buffer = s.immediately(params, (16, 16), XRGB, 0);
    let surface = s.client.surface(s.graphics);
    s.client.attach(surface, Some(buffer));
    s.client.commit(surface);
    let after = s.client.sync();
    (file, after)
}

fn answered(s: &Sharing, callback: u32) -> bool {
    s.client.seen.contains(&Seen::Done(callback))
}

fn waits(s: &Sharing) -> bool {
    s.client.waiting(&s.server) > 0
}

#[test]
fn a_commit_waits_until_its_buffer_is_written() {
    let (mut s, fences) = (sharing(4), Fake::default());
    s.server.use_fences(fences.clone());
    let (file, after) = commit_unfinished(&mut s, &fences);
    s.client.pump(&mut s.server);
    assert!(waits(&s));
    assert!(answered(&s, after), "what follows the commit does not wait");
    assert_eq!(
        s.server.turn(Some(Duration::ZERO)).unwrap(),
        0,
        "no spinning"
    );
    fences.finish(&file).unwrap();
    s.client.pump(&mut s.server);
    assert!(!waits(&s));
}

/// A GPU's driver that makes an import when the test says so, or refuses it.
struct Slow(Receiver<bool>);

impl Driver for Slow {
    fn make(&self, _: &Order) -> Option<Handles> {
        let made = self.0.recv_timeout(Duration::from_secs(1));
        made.unwrap_or(false).then(Handles::default)
    }

    fn free(&self, _: Handles) {}
}

/// Whatever comes of its import, a commit waits for it and for no longer.
#[test]
fn a_commit_waits_until_its_buffer_is_imported_or_refused() {
    for made in [true, false] {
        let (mut s, fences) = (sharing(4), Fake::default());
        s.server.use_fences(fences.clone());
        let (say, said) = channel();
        let ahead = Ahead::start(Slow(said), Default::default());
        s.server.use_importer(ahead.importer().clone());
        let (file, _) = commit_unfinished(&mut s, &fences);
        fences.finish(&file).unwrap();
        s.client.pump(&mut s.server);
        assert!(waits(&s), "the driver is not done");
        let idle = s.server.turn(Some(Duration::ZERO)).unwrap();
        assert_eq!(idle, 0, "no spinning");
        say.send(made).unwrap();
        s.server.turn(Some(Duration::from_secs(1))).unwrap();
        s.client.pump(&mut s.server);
        assert!(!waits(&s));
    }
}

#[test]
fn a_client_gone_while_its_commit_waits_is_let_go() {
    let (mut s, fences) = (sharing(4), Fake::default());
    s.server.use_fences(fences.clone());
    let _unfinished = commit_unfinished(&mut s, &fences);
    s.client.pump(&mut s.server);
    let Sharing {
        mut server, client, ..
    } = s;
    drop(client);
    settle(&mut server);
    assert_eq!(server.server().clients().count(), 0);
}

#[test]
fn flags_fail_a_buffer_asked_for_without_ending_the_client() {
    let mut s = sharing(4);
    let params = s.params();
    s.add(params, 0, 64, 0);
    s.client
        .send(|out| zwp_linux_buffer_params_v1::req::create(out, params, 16, 16, XRGB, 1));
    s.roundtrip();
    assert!(s.client.seen.contains(&Seen::Refused));
}

#[test]
fn each_refusal_is_its_protocol_error() {
    let case = |setup: fn(&mut Sharing, u32), code| {
        let mut s = sharing(4);
        let params = s.params();
        setup(&mut s, params);
        s.refused_with(code);
    };
    case(|s, p| s.add(p, 4, 64, 0), error::PLANE_IDX);
    case(
        |s, p| {
            s.add(p, 0, 64, 0);
            s.add(p, 0, 64, 0);
        },
        error::PLANE_SET,
    );
    case(
        |s, p| {
            s.immediately(p, (16, 16), XRGB, 0);
        },
        error::INCOMPLETE,
    );
    case(
        |s, p| {
            s.add(p, 0, 64, 0);
            s.immediately(p, (16, 16), ARGB, 0);
        },
        error::INVALID_FORMAT,
    );
    case(
        |s, p| {
            s.add(p, 0, 64, 0);
            s.immediately(p, (0, 16), XRGB, 0);
        },
        error::INVALID_DIMENSIONS,
    );
    case(
        |s, p| {
            s.add(p, 0, 64, 0);
            s.immediately(p, (16, 17), XRGB, 0);
        },
        error::OUT_OF_BOUNDS,
    );
    case(
        |s, p| {
            s.add(p, 0, 64, 0);
            s.immediately(p, (16, 16), XRGB, 1);
        },
        error::INVALID_WL_BUFFER,
    );
    case(
        |s, p| {
            s.add(p, 0, 64, 0);
            s.immediately(p, (16, 16), XRGB, 0);
            s.immediately(p, (16, 16), XRGB, 0);
        },
        error::ALREADY_USED,
    );
}
