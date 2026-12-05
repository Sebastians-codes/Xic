use dbus::Writer;

use super::*;

const OWNER: &str = ":1.7";
const PATH: &str = "/org/freedesktop/login1/session/_31";

fn from_logind(
    interface: &str,
    member: &str,
    signature: &str,
    fill: impl FnOnce(&mut Writer),
) -> Message {
    Message {
        kind: Kind::Signal,
        serial: 1,
        sender: OWNER.into(),
        ..Message::call("", PATH, interface, member).with(signature, fill)
    }
}

fn pause(why: &str) -> Message {
    from_logind(SESSION, "PauseDevice", "uus", |w| {
        w.uint(226);
        w.uint(1);
        w.string(why);
    })
}

const CARD: Device = Device {
    major: 226,
    minor: 1,
};

#[test]
fn accepts_the_sessions_signals() {
    let read = |m: &Message| signal(m, OWNER, PATH);
    assert_eq!(
        read(&pause("pause")),
        Some(Signal::Paused(CARD, Pause::Ask))
    );
    assert_eq!(
        read(&pause("gone")),
        Some(Signal::Paused(CARD, Pause::Gone))
    );
    let resume = from_logind(SESSION, "ResumeDevice", "uuh", |w| {
        w.uint(226);
        w.uint(1);
        w.descriptor(0);
    });
    assert_eq!(read(&resume), Some(Signal::Resumed(CARD, 0)));
    let changed = from_logind(PROPERTIES, "PropertiesChanged", "sa{sv}as", |w| {
        w.string(SESSION);
        w.array(8, |w| {
            for (name, value) in [("IdleHint", true), ("Active", false)] {
                w.structure(|w| {
                    w.string(name);
                    w.variant("b", |w| w.boolean(value));
                });
            }
        });
        w.array(4, |_| {});
    });
    assert_eq!(read(&changed), Some(Signal::Active(false)));
}

#[test]
fn rejects_signals_of_others_and_of_other_sessions() {
    let good = pause("pause");
    assert!(signal(&good, ":1.8", PATH).is_none(), "not from logind");
    assert!(signal(&good, OWNER, "/other").is_none());
    assert!(signal(&pause("nap"), OWNER, PATH).is_none());
    let mut short = good.clone();
    short.signature = "uu".into();
    assert!(signal(&short, OWNER, PATH).is_none());
}

#[test]
fn replies_are_read_only_with_the_types_asked_for() {
    let reply = |signature: &str, fill: fn(&mut Writer)| Message::default().with(signature, fill);
    let object = reply("o", |w| w.string(PATH));
    assert_eq!(path_in(&object), Ok(PATH.to_owned()));
    assert!(name_in(&object).is_err());
    let taken = reply("hb", |w| {
        w.descriptor(0);
        w.boolean(true);
    });
    assert_eq!(device_in(&taken), Ok((0, true)));
    let display = reply("v", |w| {
        w.variant("(so)", |w| {
            w.structure(|w| {
                w.string("1");
                w.string(PATH);
            });
        });
    });
    assert_eq!(object_in(&display), Ok(Some(PATH.to_owned())));
    let none = reply("v", |w| {
        w.variant("(so)", |w| {
            w.structure(|w| {
                w.string("");
                w.string("/");
            });
        });
    });
    assert_eq!(object_in(&none), Ok(None));
    assert!(flag_in(&display).is_err());
}

#[test]
fn accepts_answers_of_logind_and_the_buss_word_that_there_is_none() {
    let from = |kind, sender: &str| Message {
        kind,
        sender: sender.into(),
        ..Message::default()
    };
    assert!(answers(&from(Kind::Return, OWNER), OWNER));
    assert!(answers(&from(Kind::Error, OWNER), OWNER));
    assert!(answers(&from(Kind::Error, BUS), OWNER));
}

#[test]
fn rejects_answers_of_anyone_else() {
    let from = |kind, sender: &str| Message {
        kind,
        sender: sender.into(),
        ..Message::default()
    };
    for (kind, sender) in [
        (Kind::Return, ":1.8"),
        (Kind::Return, BUS),
        (Kind::Error, ":1.8"),
        (Kind::Signal, OWNER),
    ] {
        assert!(!answers(&from(kind, sender), OWNER), "{kind:?} {sender}");
    }
}
