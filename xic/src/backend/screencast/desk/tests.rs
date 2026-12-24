use super::*;

const ASKER: &str = ":1.5";
const ONE: &str = "/session/one";
const STRANGER: &str = ":1.4242";

/// A desk that [`ASKER`] may ask.
fn ours() -> Desk {
    Desk::for_front(Some(ASKER.into()))
}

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
    let mut desk = ours();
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
        wanted: Wanted {
            screens: true,
            windows: true,
            app: "app".into(),
        },
    };
    assert_eq!(acts, [share]);
    desk
}

const STREAM: Stream = Stream {
    node: 44,
    position: Some((-10, 0)),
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

/// What viewers are told of `stream`: whether it has a place, and its kind.
fn told(stream: Stream) -> (bool, u32) {
    let mut acts = Vec::new();
    started().started(1, stream, &mut acts);
    let [Act::Say(said)] = &acts[..] else {
        panic!("{acts:?}");
    };
    let mut read = said.arguments();
    read.uint().unwrap();
    let mut results = read.array(b'{').unwrap();
    results.pad(8).unwrap();
    results.string().unwrap();
    results.variant().unwrap();
    let mut streams = results.array(b'(').unwrap();
    streams.pad(8).unwrap();
    streams.uint().unwrap();
    let mut facts = streams.array(b'{').unwrap();
    let (mut place, mut kind) = (false, 0);
    while !facts.is_empty() {
        facts.pad(8).unwrap();
        let (key, signature) = (facts.string().unwrap(), facts.variant().unwrap());
        place |= key == "position";
        match key {
            "source_type" => kind = facts.uint().unwrap(),
            _ => facts.skip(signature).unwrap(),
        }
    }
    (place, kind)
}

#[test]
fn a_monitor_is_told_with_its_place_and_a_window_without_one() {
    assert_eq!(told(STREAM), (true, MONITORS));
    let window = Stream {
        position: None,
        ..STREAM
    };
    assert_eq!(told(window), (false, WINDOWS));
}

#[test]
fn what_a_program_takes_is_what_the_user_picks_from() {
    for (types, screens, windows) in [(1, true, false), (2, false, true), (7, true, true)] {
        let mut desk = ours();
        hear(&mut desk, &cast("CreateSession", ONE, &[]));
        let select = cast("SelectSources", ONE, &[("types", types)]);
        assert_eq!(response(&hear(&mut desk, &select)), 0);
        let acts = hear(&mut desk, &cast("Start", ONE, &[]));
        let [Act::Share { wanted, .. }] = &acts[..] else {
            panic!("{acts:?}");
        };
        assert_eq!((wanted.screens, wanted.windows), (screens, windows));
    }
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
    // Twice, unknown, something made for it, a pointer told of apart.
    assert_eq!(
        response(&hear(&mut desk, &cast("CreateSession", ONE, &[]))),
        2
    );
    assert_eq!(response(&hear(&mut desk, &cast("Start", ONE, &[]))), 2);
    assert_eq!(response(&hear(&mut desk, &cast("Start", "/none", &[]))), 2);
    for wrong in [("types", 4), ("types", 0), ("cursor_mode", 4)] {
        let mut desk = ours();
        hear(&mut desk, &cast("CreateSession", ONE, &[]));
        let acts = hear(&mut desk, &cast("SelectSources", ONE, &[wrong]));
        assert_eq!(response(&acts), 2, "{wrong:?}");
    }
}

#[test]
fn rejects_more_sessions_than_anyone_needs() {
    let mut desk = ours();
    let mut open = |n: usize| {
        let create = cast("CreateSession", &format!("/s/{n}"), &[]);
        response(&hear(&mut desk, &create))
    };
    assert!((0..MOST_SESSIONS).all(|n| open(n) == 0));
    assert_eq!(open(MOST_SESSIONS), 2);
}

#[test]
fn malformed_and_unknown_calls_are_errors() {
    let mut desk = ours();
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
    let mut desk = ours();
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

fn shot(member: &str, options: impl FnOnce(&mut Writer)) -> Message {
    call(PATH, SHOT, member).with("ossa{sv}", |w| {
        ["/request/one", "app", ""].iter().for_each(|s| w.string(s));
        w.array(8, options);
    })
}

fn target(target: u32) -> Message {
    shot("Screenshot", |w| {
        entry(w, "target", "u", |w| w.uint(target))
    })
}

fn take(shot: u64, want: Want) -> [Act; 1] {
    [Act::Take { shot, want }]
}

#[test]
fn a_screenshot_is_of_the_screen_or_of_an_area_and_told_by_its_file() {
    let mut desk = ours();
    let plain = shot("Screenshot", |_| {});
    assert_eq!(hear(&mut desk, &plain), take(1, Want::Screen));
    let asks = |w: &mut Writer| entry(w, "interactive", "b", |w| w.boolean(true));
    let interactive = shot("Screenshot", asks);
    assert_eq!(hear(&mut desk, &interactive), take(2, Want::Area));
    assert_eq!(hear(&mut desk, &target(1)), take(3, Want::Screen));
    assert_eq!(hear(&mut desk, &target(4)), take(4, Want::Area));
    let mut acts = Vec::new();
    desk.took(1, Ok(Taken::Picture("file:///a.png".into())), &mut acts);
    assert_eq!(response(&acts), 0);
    let [Act::Say(said)] = &acts[..] else {
        panic!("{acts:?}");
    };
    let mut read = said.arguments();
    read.uint().unwrap();
    let mut results = read.array(b'{').unwrap();
    results.pad(8).unwrap();
    let told = [results.string(), results.variant(), results.string()];
    assert_eq!(told.map(Result::unwrap), ["uri", "s", "file:///a.png"]);
}

#[test]
fn a_colour_is_told_as_three_numbers() {
    let mut desk = ours();
    let pick = shot("PickColor", |_| {});
    assert_eq!(hear(&mut desk, &pick), take(1, Want::Colour));
    let mut acts = Vec::new();
    desk.took(1, Ok(Taken::Colour([1.0, 0.0, 0.5])), &mut acts);
    let [Act::Say(said)] = &acts[..] else {
        panic!("{acts:?}");
    };
    let numbers = [1.0_f64, 0.0, 0.5].map(f64::to_le_bytes).concat();
    assert!(said.body.ends_with(&numbers));
    let mut whole = said.arguments();
    whole.uint().unwrap();
    whole.skip("a{sv}").unwrap();
    assert!(whole.is_empty());
}

#[test]
fn a_shot_taken_back_ends_and_a_late_one_is_not_told() {
    let mut desk = ours();
    hear(&mut desk, &target(4));
    let acts = hear(&mut desk, &call("/request/one", REQUEST, "Close"));
    assert_eq!((response(&acts), &acts[0]), (1, &Act::End(1)));
    let mut late = Vec::new();
    desk.took(1, Err(Response::Failed), &mut late);
    assert_eq!(late, []);
}

#[test]
fn rejects_shots_of_windows_and_more_than_anyone_needs() {
    let mut desk = ours();
    assert_eq!(response(&hear(&mut desk, &target(2))), 2);
    for number in 1..=4 {
        assert_eq!(hear(&mut desk, &target(1)), take(number, Want::Screen));
    }
    assert_eq!(response(&hear(&mut desk, &target(1))), 2);
}

/// `name` went from one to another on the bus, as the bus says.
fn passed(name: &str, from: &str, to: &str) -> Message {
    Message {
        kind: Kind::Signal,
        sender: BUS.into(),
        member: "NameOwnerChanged".into(),
        ..Message::default()
    }
    .with("sss", |w| [name, from, to].iter().for_each(|s| w.string(s)))
}

/// All that shows or tells of the screen.
fn asked() -> [Message; 4] {
    [
        shot("Screenshot", |_| {}),
        shot("PickColor", |_| {}),
        cast("CreateSession", ONE, &[]),
        cast("Start", ONE, &[]),
    ]
}

#[test]
fn accepts_the_portal_once_it_has_its_name_and_whoever_has_it_next() {
    let mut desk = Desk::default();
    let plain = shot("Screenshot", |_| {});
    assert_eq!(hear(&mut desk, &passed(FRONT, "", ASKER)), []);
    assert_eq!(hear(&mut desk, &plain), take(1, Want::Screen));
    // It is started anew: the one before is nobody now.
    hear(&mut desk, &passed(FRONT, ASKER, STRANGER));
    assert!(refused(&hear(&mut desk, &plain)).contains("AccessDenied"));
    let mut next = plain;
    next.sender = STRANGER.into();
    assert_eq!(hear(&mut desk, &next), take(2, Want::Screen));
}

#[test]
fn rejects_the_screen_to_anyone_but_the_portal() {
    for mut desk in [ours(), Desk::default()] {
        // Another's name says nothing, nor does what another says of names.
        hear(&mut desk, &passed("org.example.App", "", STRANGER));
        let mut lie = passed(FRONT, "", STRANGER);
        lie.sender = STRANGER.into();
        hear(&mut desk, &lie);
        for mut call in asked() {
            call.sender = STRANGER.into();
            let why = refused(&hear(&mut desk, &call)).to_owned();
            assert!(why.contains("AccessDenied"), "{}: {why}", call.member);
        }
    }
    // The portal gone, nobody is to ask until there is one.
    let mut desk = ours();
    hear(&mut desk, &passed(FRONT, ASKER, ""));
    for call in asked() {
        assert!(refused(&hear(&mut desk, &call)).contains("AccessDenied"));
    }
}

/// The portal reads these as it starts, before it has its name.
#[test]
fn accepts_anyone_who_asks_what_there_is() {
    let mut desk = Desk::default();
    for interface in [CAST, SHOT] {
        let mut all = call(PATH, PROPERTIES, "GetAll").with("s", |w| w.string(interface));
        all.sender = STRANGER.into();
        let acts = hear(&mut desk, &all);
        assert!(matches!(&acts[..], [Act::Say(m)] if m.kind == Kind::Return));
    }
}
