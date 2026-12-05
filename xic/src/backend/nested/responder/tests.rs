use std::os::unix::net::UnixStream;

use wire::codec::Fixed;
use wire::proto::{
    wl_callback, wl_pointer, wl_registry, wp_presentation_feedback, xdg_surface,
    zwp_relative_pointer_v1,
};

use super::*;

/// A responder that asked for its globals, and the compositor's end.
fn started() -> (Responder, Conn, Conn) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let (mut conn, host) = (
        Conn::new(ours, 1 << 16).unwrap(),
        Conn::new(theirs, 1 << 16).unwrap(),
    );
    let mut responder = Responder::default();
    responder.start(&mut conn).unwrap();
    (responder, conn, host)
}

fn tell(host: &mut Conn, write: impl FnOnce(&mut Out) -> Result<(), Error>) {
    host.send(write).unwrap();
    host.flush().unwrap();
}

/// Reads what the compositor sent and handles all of it.
fn hear(responder: &mut Responder, conn: &mut Conn, asked: &Asked) {
    conn.fill().unwrap();
    while responder.hear(conn, asked).unwrap() {}
}

/// Every global announced and the window configured.
fn opened(asked: &Asked) -> (Responder, Conn, Conn) {
    let (mut responder, mut conn, mut host) = started();
    let (registry, announced) = (responder.registry, responder.announced);
    tell(&mut host, |out| {
        for (name, (iface, version)) in (1..).zip(WANTED) {
            wl_registry::ev::global(out, registry, name, iface.name(), version)?;
        }
        wl_callback::ev::done(out, announced, 0)
    });
    hear(&mut responder, &mut conn, asked);
    let shell = responder.shell;
    tell(&mut host, |out| xdg_surface::ev::configure(out, shell, 1));
    hear(&mut responder, &mut conn, asked);
    (responder, conn, host)
}

fn asked(relative: bool, paced: bool) -> Asked {
    Asked {
        length: Duration::from_secs(1),
        fullscreen: None,
        relative,
        paced,
    }
}

fn moved(responder: &Responder, host: &mut Conn, x: i32) {
    let pointer = responder.pointer;
    let at = |v: i32| Fixed(v * 256);
    tell(host, |out| {
        wl_pointer::ev::motion(out, pointer, 5, at(x), at(7))
    });
}

fn words(responder: &Responder, kind: &str) -> Vec<Vec<String>> {
    let lines = responder.lines.lines().filter(|l| l.starts_with(kind));
    lines
        .map(|l| l.split(' ').map(str::to_owned).collect())
        .collect()
}

#[test]
fn answers_each_motion_at_once_with_a_picture_of_it() {
    let asked = asked(false, false);
    let (mut responder, mut conn, mut host) = opened(&asked);
    responder.draw(&mut conn, &asked).unwrap();
    for x in [10, 20] {
        moved(&responder, &mut host, x);
        hear(&mut responder, &mut conn, &asked);
        responder.draw(&mut conn, &asked).unwrap();
    }
    let heard = words(&responder, "recv");
    assert_eq!(heard.len(), 2);
    assert_eq!(heard[1][2..], ["2", "5", "20", "7"]);
    // The first picture shows the window; each later one a motion.
    let counts: Vec<String> = words(&responder, "commit")
        .into_iter()
        .map(|w| w[3].clone())
        .collect();
    assert_eq!(counts, ["0", "1", "2"]);
}

#[test]
fn paced_motion_waits_for_the_frame_callback_and_goes_out_together() {
    let asked = asked(false, true);
    let (mut responder, mut conn, mut host) = opened(&asked);
    responder.draw(&mut conn, &asked).unwrap();
    for x in [10, 20] {
        moved(&responder, &mut host, x);
        hear(&mut responder, &mut conn, &asked);
        responder.draw(&mut conn, &asked).unwrap();
    }
    assert_eq!(words(&responder, "commit").len(), 1, "no callback yet");
    let callback = responder.callback;
    tell(&mut host, |out| wl_callback::ev::done(out, callback, 0));
    hear(&mut responder, &mut conn, &asked);
    responder.draw(&mut conn, &asked).unwrap();
    let commits = words(&responder, "commit");
    assert_eq!((commits.len(), &*commits[1][3]), (2, "2"));
}

#[test]
fn a_paced_picture_takes_its_callback_id_before_its_feedback_id() {
    let asked = asked(false, true);
    let (mut responder, mut conn, _host) = opened(&asked);
    responder.draw(&mut conn, &asked).unwrap();
    let (feedback, _) = responder.asked[0];
    assert!(responder.callback != 0 && responder.callback < feedback);
}

#[test]
fn notes_when_a_picture_was_shown_and_forgets_its_feedback() {
    let asked = asked(false, false);
    let (mut responder, mut conn, mut host) = opened(&asked);
    responder.draw(&mut conn, &asked).unwrap();
    let (feedback, picture) = responder.asked[0];
    tell(&mut host, |out| {
        wp_presentation_feedback::ev::presented(out, feedback, 0, 3, 500, 6_060_606, 0, 9, 7)
    });
    hear(&mut responder, &mut conn, &asked);
    assert_eq!(
        words(&responder, "shown")[0][1..],
        [
            picture.to_string(),
            "3000000500".into(),
            "6060606".into(),
            "7".into()
        ]
    );
    assert!(responder.asked.is_empty());
}

#[test]
fn locked_it_answers_relative_motion_and_not_the_pointer() {
    let asked = asked(true, false);
    let (mut responder, mut conn, mut host) = opened(&asked);
    moved(&responder, &mut host, 10);
    let relative = responder.relative;
    let by = |v: i32| Fixed(v * 256);
    tell(&mut host, |out| {
        zwp_relative_pointer_v1::ev::relative_motion(
            out,
            relative,
            0,
            900,
            by(1),
            by(0),
            by(3),
            by(-2),
        )
    });
    hear(&mut responder, &mut conn, &asked);
    let heard = words(&responder, "recv");
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0][2..], ["1", "900", "3", "-2"]);
}
