use super::*;

const ASKER: &str = ":1.5";
const ONE: &str = "/session/one";

fn call(path: &str, interface: &str, member: &str) -> Message {
    Message {
        serial: 9,
        sender: ASKER.into(),
        ..Message::call(NAME, path, interface, member)
    }
}

fn cast(member: &str, session: &str, options: &[(&str, u32)]) -> Message {
    let start = member == "Start";
    let signature = if start { "oossa{sv}" } else { "oosa{sv}" };
    call(PATH, CAST, member).with(signature, |w| {
        w.string("/request/one");
        w.string(session);
        w.string("app");
        if start {
            w.string("");
        }
        w.array(8, |w| {
            for (key, value) in options {
                entry(w, key, "u", |w| w.uint(*value));
            }
        });
    })
}

fn hear(desk: &mut Desk, message: &Message) -> Vec<Act> {
    let mut acts = Vec::new();
    desk.hear(message, &mut acts);
    acts
}

/// The response in what was said to a call.
fn response(acts: &[Act]) -> u32 {
    let said = acts.iter().find_map(|act| match act {
        Act::Say(m) if m.kind == Kind::Return => Some(m),
        _ => None,
    });
    let said = said.unwrap_or_else(|| panic!("no answer in {acts:?}"));
    assert_eq!(
        (said.reply_serial, said.destination.as_str()),
        (Some(9), ASKER)
    );
    said.arguments().uint().unwrap()
}

fn refused(acts: &[Act]) -> &str {
    match acts {
        [Act::Say(m)] if m.kind == Kind::Error => &m.error,
        _ => panic!("no error in {acts:?}"),
    }
}

fn started() -> Desk {
    let mut desk = Desk::default();
    assert_eq!(
        response(&hear(&mut desk, &cast("CreateSession", ONE, &[]))),
        0
    );
    let wanted = [("types", 3), ("cursor_mode", EMBEDDED), ("odd", 1)];
    assert_eq!(
        response(&hear(&mut desk, &cast("SelectSources", ONE, &wanted))),
        0
    );
    let acts = hear(&mut desk, &cast("Start", ONE, &[]));
    let share = Act::Share {
        session: 1,
        pointer: true,
    };
    assert_eq!(acts, [share]);
    desk
}

const STREAM: Stream = Stream {
    node: 44,
    position: (-10, 0),
    size: (640, 480),
};

#[test]
fn a_share_is_asked_for_and_answered_with_its_node() {
    let mut desk = started();
    let mut acts = Vec::new();
    desk.started(1, STREAM, &mut acts);
    assert_eq!(response(&acts), 0);
    let [Act::Say(said)] = &acts[..] else {
        panic!("{acts:?}");
    };
    let mut read = said.arguments();
    read.uint().unwrap();
    let mut results = read.array(b'{').unwrap();
    results.pad(8).unwrap();
    assert_eq!(results.string().unwrap(), "streams");
    assert_eq!(results.variant().unwrap(), "a(ua{sv})");
    let mut streams = results.array(b'(').unwrap();
    streams.pad(8).unwrap();
    assert_eq!(streams.uint().unwrap(), 44);
    // The whole of it is as its signature says.
    let mut whole = said.arguments();
    whole.uint().unwrap();
    whole.skip("a{sv}").unwrap();
    assert!(whole.is_empty());
}

#[test]
fn a_closed_session_ends_its_share_and_is_not_told_so() {
    let mut desk = started();
    desk.started(1, STREAM, &mut Vec::new());
    let acts = hear(&mut desk, &call(ONE, SESSION, "Close"));
    assert!(matches!(&acts[..], [Act::End(1), Act::Say(m)] if m.kind == Kind::Return));
    assert!(refused(&hear(&mut desk, &call(ONE, SESSION, "Close"))).contains("UnknownObject"));
}

#[test]
fn a_start_taken_back_or_refused_is_answered_and_its_session_over() {
    let mut desk = started();
    let acts = hear(&mut desk, &call("/request/one", REQUEST, "Close"));
    assert_eq!(response(&acts), 1);
    assert!(acts.contains(&Act::End(1)));
    let mut desk = started();
    let mut acts = Vec::new();
    desk.refused(1, Response::Failed, &mut acts);
    assert_eq!(response(&acts), 2);
    let closed = |a: &Act| matches!(a, Act::Say(m) if m.member == "Closed" && m.path == ONE);
    assert!(acts.iter().any(closed));
}

#[test]
fn whoever_leaves_the_bus_takes_their_sessions_along() {
    let mut desk = started();
    let left = |name: &str, sender: &str| {
        let signal = Message {
            kind: Kind::Signal,
            sender: sender.into(),
            ..call("/org/freedesktop/DBus", BUS, "NameOwnerChanged")
        };
        signal.with("sss", |w| [name, name, ""].iter().for_each(|s| w.string(s)))
    };
    assert_eq!(hear(&mut desk, &left(":1.6", BUS)), []);
    // Said by someone else.
    assert_eq!(hear(&mut desk, &left(ASKER, ":1.6")), []);
    assert_eq!(hear(&mut desk, &left(ASKER, BUS)), [Act::End(1)]);
}

#[test]
fn rejects_what_belongs_to_another_or_cannot_be_shown() {
    let mut desk = started();
    let mut other = call(ONE, SESSION, "Close");
    other.sender = ":1.6".into();
    let mut acts = Vec::new();
    desk.hear(&other, &mut acts);
    assert!(refused(&acts).contains("UnknownObject"));
    // Twice, unknown, windows only, a pointer told of apart.
    assert_eq!(
        response(&hear(&mut desk, &cast("CreateSession", ONE, &[]))),
        2
    );
    assert_eq!(response(&hear(&mut desk, &cast("Start", ONE, &[]))), 2);
    assert_eq!(response(&hear(&mut desk, &cast("Start", "/none", &[]))), 2);
    for wrong in [("types", 2), ("cursor_mode", 4)] {
        let mut desk = Desk::default();
        hear(&mut desk, &cast("CreateSession", ONE, &[]));
        let acts = hear(&mut desk, &cast("SelectSources", ONE, &[wrong]));
        assert_eq!(response(&acts), 2, "{wrong:?}");
    }
}

#[test]
fn rejects_more_sessions_than_anyone_needs() {
    let mut desk = Desk::default();
    let mut open = |n: usize| {
        let create = cast("CreateSession", &format!("/s/{n}"), &[]);
        response(&hear(&mut desk, &create))
    };
    assert!((0..MOST_SESSIONS).all(|n| open(n) == 0));
    assert_eq!(open(MOST_SESSIONS), 2);
}

#[test]
fn malformed_and_unknown_calls_are_errors() {
    let mut desk = Desk::default();
    let cut = call(PATH, CAST, "CreateSession").with("oosa{sv}", |w| w.uint(900));
    assert!(refused(&hear(&mut desk, &cut)).contains("InvalidArgs"));
    let bare = call(PATH, CAST, "Start");
    assert!(refused(&hear(&mut desk, &bare)).contains("InvalidArgs"));
    let odd = call(PATH, CAST, "Dance").with("oos", |_| {});
    assert!(refused(&hear(&mut desk, &odd)).contains("UnknownMethod"));
}

#[test]
fn it_says_what_it_can_do() {
    let get = |name: &str| {
        let get = call(PATH, PROPERTIES, "Get");
        get.with("ss", |w| [CAST, name].iter().for_each(|s| w.string(s)))
    };
    let mut desk = Desk::default();
    let acts = hear(&mut desk, &get("AvailableCursorModes"));
    let [Act::Say(said)] = &acts[..] else {
        panic!("{acts:?}");
    };
    let mut read = said.arguments();
    assert_eq!((read.variant().unwrap(), read.uint().unwrap()), ("u", 3));
    assert!(refused(&hear(&mut desk, &get("none"))).contains("UnknownProperty"));
    let all = call(PATH, PROPERTIES, "GetAll").with("s", |w| w.string(CAST));
    let acts = hear(&mut desk, &all);
    assert!(matches!(&acts[..], [Act::Say(m)] if m.signature == "a{sv}"));
}
