//! The session against a fake bus on the other end of a socket: finding our
//! session, taking devices, pausing and resuming them in logind's order,
//! asking without waiting, and giving everything back.

use std::fs::File;
use std::thread;
use std::time::{Duration, Instant};

use xic::backend::session::{News, Session};
use xic::event_loop::EventLoop;
use xic::event_loop::hardware::Hardware;
use xic::server::Settings;
use xic::session::Request;

#[path = "logind/fake.rs"]
mod fake;
#[path = "../src/scratch.rs"]
mod scratch;

use fake::{CARD, Known, LIMIT, PATH, SEAT, content, logind, told, who};

/// The next `count` pieces of news, however long within the limit.
fn news(session: &mut Session, count: usize) -> Vec<News> {
    let start = Instant::now();
    let mut found = Vec::new();
    while found.len() < count {
        session.hear(&mut found).unwrap();
        assert!(start.elapsed() < LIMIT, "only {found:?}");
        thread::yield_now();
    }
    found
}

#[test]
fn a_device_paused_is_acknowledged_once_stopped_and_comes_back_with_a_new_descriptor() {
    let (socket, bus) = logind(Known::Pid);
    let mut session = Session::open(socket, &who()).unwrap();
    assert!(session.active());
    assert_eq!(session.seat(), Some(SEAT));
    assert_eq!(session.vt(), 3);
    session.take(CARD).unwrap();
    let mut asked = news(&mut session, 2).into_iter();
    let Some(News::Taken {
        device: CARD,
        descriptor,
        paused: false,
    }) = asked.next()
    else {
        panic!("not taken");
    };
    assert_eq!(content(File::from(descriptor)), "first");
    assert!(matches!(asked.next(), Some(News::Stop(CARD, true))));
    // logind says nothing more until it hears that we stopped.
    session.stopped(CARD).unwrap();
    let back = news(&mut session, 1);
    let [News::Use(CARD, again)] = &back[..] else {
        panic!("{back:?}");
    };
    assert_eq!(content(File::from(again.try_clone().unwrap())), "again");
    session.switch_to(2).unwrap();
    drop(session);
    let heard = bus.join().unwrap();
    let taken = [
        "TakeControl",
        "VTNr",
        "Active",
        "TakeDevice",
        "PauseDeviceComplete",
    ];
    assert!(heard.windows(5).any(|w| w == taken), "{heard:?}");
    let given = ["SwitchTo", "ReleaseDevice", "ReleaseControl"];
    assert!(heard.ends_with(&given.map(String::from)), "{heard:?}");
}

#[test]
fn a_session_is_found_by_its_id_or_the_users_display_when_our_process_is_in_none() {
    for (known, asked) in [(Known::Id, "GetSession"), (Known::User, "Display")] {
        let (socket, bus) = logind(known);
        let session = Session::open(socket, &who()).unwrap();
        assert_eq!(session.path, PATH);
        drop(session);
        let heard = bus.join().unwrap();
        assert_eq!(heard[2], "GetSessionByPID");
        assert!(heard.iter().any(|m| m == asked), "{heard:?}");
    }
}

#[test]
fn the_loop_answers_a_pause_while_nothing_uses_the_device() {
    let (socket, bus, calls) = told(Known::Pid);
    let mut session = Session::open(socket, &who()).unwrap();
    session.take_now(CARD).unwrap();
    let mut server = EventLoop::headless(Settings::default());
    server.use_hardware(Hardware::new(Some(session), None));
    let start = Instant::now();
    while !calls.try_iter().any(|call| call == "PauseDeviceComplete") {
        server.turn(Some(Duration::from_millis(10))).unwrap();
        assert!(start.elapsed() < LIMIT, "never answered");
    }
    drop(server);
    assert!(
        bus.join()
            .unwrap()
            .ends_with(&["ReleaseControl".to_owned()])
    );
}

#[test]
fn rejects_a_session_another_controls_and_a_device_without_its_descriptor() {
    let (socket, bus) = logind(Known::Taken);
    let error = Session::open(socket, &who()).unwrap_err().to_string();
    assert!(error.contains("TakeControl refused"), "{error}");
    let heard = bus.join().unwrap();
    assert!(!heard.iter().any(|m| m == "ReleaseControl"), "{heard:?}");
    let (socket, bus) = logind(Known::Empty);
    let mut session = Session::open(socket, &who()).unwrap();
    assert!(session.take_now(CARD).is_err());
    session.take(CARD).unwrap();
    let refused = news(&mut session, 1);
    assert!(
        matches!(refused[..], [News::Refused(Request::Take(CARD), _)]),
        "{refused:?}"
    );
    drop(session);
    drop(bus.join().unwrap());
}

#[test]
fn asking_never_waits_for_a_logind_that_says_nothing() {
    let (socket, bus) = logind(Known::Mute);
    let mut session = Session::open(socket, &who()).unwrap();
    let start = Instant::now();
    session.take(CARD).unwrap();
    let mut found = Vec::new();
    session.hear(&mut found).unwrap();
    assert!(start.elapsed() < LIMIT && found.is_empty(), "{found:?}");
    drop(session);
    let heard = bus.join().unwrap();
    assert!(heard.iter().any(|m| m == "TakeDevice"), "{heard:?}");
}

#[test]
fn what_logind_refuses_comes_back_as_news_with_what_was_asked() {
    let (socket, bus) = logind(Known::Refusing);
    let mut session = Session::open(socket, &who()).unwrap();
    session.take(CARD).unwrap();
    session.switch_to(4).unwrap();
    let found = news(&mut session, 2);
    let [News::Refused(take, why), News::Refused(switch, _)] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!((*take, *switch), (Request::Take(CARD), Request::Switch(4)));
    assert!(why.contains("org.freedesktop.login1"), "{why}");
    drop(session);
    drop(bus.join().unwrap());
}

#[test]
fn a_device_given_back_before_it_came_is_never_told_of() {
    let (socket, bus) = logind(Known::Pid);
    let mut session = Session::open(socket, &who()).unwrap();
    session.take(CARD).unwrap();
    session.release(CARD).unwrap();
    // The pause that follows the take finds nothing held.
    let found = news(&mut session, 1);
    assert!(matches!(found[..], [News::Released(CARD)]), "{found:?}");
    drop(session);
    let heard = bus.join().unwrap();
    let given = ["ReleaseDevice", "PauseDeviceComplete"];
    assert!(
        given.iter().all(|g| heard.iter().any(|m| m == g)),
        "{heard:?}"
    );
    assert_eq!(heard.iter().filter(|m| *m == "ReleaseDevice").count(), 1);
}

/// A sysfs with one keyboard, as `udev::inputs` reads one.
fn keyboard_sys(name: &str) -> scratch::Scratch {
    let parent = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let sys = scratch::Scratch::under(parent, name);
    let at = sys.join("class/input/event2");
    std::fs::create_dir_all(at.join("device/capabilities")).unwrap();
    std::fs::write(at.join("dev"), "13:66\n").unwrap();
    std::fs::write(at.join("device/name"), "AT Translated Set 2 keyboard\n").unwrap();
    for (file, bits) in [
        ("capabilities/ev", "120013"),
        (
            "capabilities/key",
            "402000007 ff803078f800d001 feffffdfffcfffff fffffffffffffffe",
        ),
        ("capabilities/rel", "0"),
        ("capabilities/abs", "0"),
        ("properties", "0"),
    ] {
        std::fs::write(at.join("device").join(file), format!("{bits}\n")).unwrap();
    }
    sys
}

#[test]
fn starting_input_asks_logind_for_each_keyboard_and_gives_clients_the_keymap() {
    let (socket, bus, calls) = told(Known::Pid);
    let session = Session::open(socket, &who()).unwrap();
    let mut server = EventLoop::headless(Settings::default());
    server.use_hardware(Hardware::new(Some(session), None));
    let sys = keyboard_sys("input-start");
    server.start_input(&sys).unwrap();
    let start = Instant::now();
    while !calls.try_iter().any(|call| call == "TakeDevice") {
        server.turn(Some(Duration::from_millis(10))).unwrap();
        assert!(start.elapsed() < LIMIT, "never asked");
    }
    assert!(server.server().shared.keymap.is_some(), "no keymap");
    drop(server);
    drop(bus.join().unwrap());
}

#[test]
fn starting_input_without_a_session_says_why() {
    let mut server = EventLoop::headless(Settings::default());
    let sys = keyboard_sys("input-none");
    let error = server.start_input(&sys).unwrap_err().to_string();
    assert!(error.contains("no session"), "{error}");
}
