//! The session against a fake bus on the other end of a socket: finding our
//! session, taking devices, pausing and resuming them in logind's order, and
//! giving everything back.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use dbus::Writer;
use dbus::message::{self, Kind, Message, NO_REPLY};
use xic::backend::dbus::{receive, send};
use xic::backend::session::{News, Session, Whoami};
use xic::event_loop::EventLoop;
use xic::event_loop::hardware::Hardware;
use xic::server::Settings;
use xic::session::Device;

const LIMIT: Duration = Duration::from_secs(2);
const OWNER: &str = ":1.1";
const PATH: &str = "/org/freedesktop/login1/session/_37";
const SEAT: &str = "/org/freedesktop/login1/seat/seat0";
const CARD: Device = Device {
    major: 226,
    minor: 2,
};

/// What the fake logind knows of our session.
#[derive(Clone, Copy, PartialEq)]
enum Known {
    Pid,
    Id,
    User,
    /// Found, but another program controls it.
    Taken,
    /// `TakeDevice` answers without the descriptor.
    Empty,
}

struct Fake {
    socket: UnixStream,
    known: Known,
    read: Vec<u8>,
    serial: u32,
    /// Each call heard, by its member, and the reply serial of the signals
    /// sent.
    heard: Vec<String>,
    /// And told as it comes.
    tell: Sender<String>,
}

fn named(path: &str) -> impl FnOnce(&mut Writer) + '_ {
    |w| w.string(path)
}

fn object(w: &mut Writer, id: &str, path: &str) {
    w.variant("(so)", |w| {
        w.structure(|w| {
            w.string(id);
            w.string(path);
        });
    });
}

/// A file whose content says which descriptor it is.
fn file(content: &str) -> File {
    let mut file = File::from(xic::backend::shm::anonymous(64).unwrap());
    file.write_all(content.as_bytes()).unwrap();
    file
}

fn content(of: File) -> String {
    let mut of = of;
    of.rewind().unwrap();
    let mut found = Vec::new();
    of.read_to_end(&mut found).unwrap();
    String::from_utf8_lossy(&found)
        .trim_end_matches('\0')
        .to_owned()
}

impl Fake {
    fn line(&mut self) -> String {
        loop {
            if let Some(end) = self.read.windows(2).position(|w| w == b"\r\n") {
                let line = self.read.drain(..end + 2).collect::<Vec<_>>();
                return String::from_utf8_lossy(&line[..end]).into_owned();
            }
            assert!(self.more(), "no login");
        }
    }

    /// False once the other end is gone.
    fn more(&mut self) -> bool {
        let mut room = [0; 4096];
        match receive(self.socket.as_fd(), &mut room, &mut VecDeque::new()) {
            Ok(0) | Err(_) => false,
            Ok(count) => {
                self.read.extend_from_slice(&room[..count]);
                true
            }
        }
    }

    fn write(&mut self, message: Message, with: Option<&File>) {
        self.serial += 1;
        let mut message = Message {
            serial: self.serial,
            sender: OWNER.into(),
            ..message
        };
        message.descriptors = u32::from(with.is_some());
        let bytes = message.encode();
        let descriptors: Vec<_> = with.map(AsRawFd::as_raw_fd).into_iter().collect();
        let sent = send(self.socket.as_fd(), &bytes, &descriptors).unwrap();
        assert_eq!(sent, bytes.len());
    }

    fn answer(&mut self, to: &Message, signature: &str, fill: impl FnOnce(&mut Writer)) {
        let reply = Message {
            kind: Kind::Return,
            reply_serial: Some(to.serial),
            ..Message::default()
        };
        self.write(reply.with(signature, fill), None);
    }

    fn refuse(&mut self, to: &Message) {
        let reply = Message {
            kind: Kind::Error,
            reply_serial: Some(to.serial),
            error: "org.freedesktop.login1.NoSessionForPID".into(),
            ..Message::default()
        };
        self.write(reply.with("s", |w| w.string("no")), None);
    }

    fn signal(&mut self, interface: &str, member: &str, body: Message, with: Option<&File>) {
        let signal = Message {
            kind: Kind::Signal,
            path: PATH.into(),
            interface: interface.into(),
            member: member.into(),
            ..body
        };
        self.write(signal, with);
    }

    fn pause(&mut self, why: &str) {
        let body = Message::default().with("uus", |w| {
            w.uint(CARD.major);
            w.uint(CARD.minor);
            w.string(why);
        });
        self.signal("org.freedesktop.login1.Session", "PauseDevice", body, None);
    }

    fn call(&mut self, call: Message) {
        let mut arguments = call.arguments();
        let first = call
            .signature
            .starts_with('s')
            .then(|| arguments.string().unwrap());
        let property = (call.member == "Get").then(|| arguments.string().unwrap());
        let what = property.unwrap_or(&call.member).to_owned();
        self.heard.push(what.clone());
        let _ = self.tell.send(what.clone());
        match (what.as_str(), self.known) {
            ("Hello", _) => self.answer(&call, "s", named(":1.9")),
            ("GetNameOwner", _) => self.answer(&call, "s", named(OWNER)),
            ("GetSessionByPID", Known::Pid | Known::Taken | Known::Empty) => {
                self.answer(&call, "o", named(PATH));
            }
            ("TakeControl", Known::Taken) => self.refuse(&call),
            ("TakeDevice", Known::Empty) => self.answer(&call, "hb", |w| {
                w.descriptor(0);
                w.boolean(false);
            }),
            ("GetSession", Known::Id) => {
                assert_eq!(first, Some("7"));
                self.answer(&call, "o", named(PATH));
            }
            ("GetUser", Known::User) => self.answer(&call, "o", named("/u")),
            ("Display", _) => self.answer(&call, "v", |w| object(w, "7", PATH)),
            ("Seat", _) => self.answer(&call, "v", |w| object(w, "seat0", SEAT)),
            ("Active", _) => self.answer(&call, "v", |w| w.variant("b", |w| w.boolean(true))),
            ("VTNr", _) => self.answer(&call, "v", |w| w.variant("u", |w| w.uint(3))),
            ("TakeDevice", _) => {
                let reply = Message {
                    kind: Kind::Return,
                    reply_serial: Some(call.serial),
                    ..Message::default()
                };
                let reply = reply.with("hb", |w| {
                    w.descriptor(0);
                    w.boolean(false);
                });
                self.write(reply, Some(&file("first")));
                self.pause("pause");
            }
            ("PauseDeviceComplete", _) => {
                assert_eq!(call.flags & NO_REPLY, NO_REPLY);
                let body = Message::default().with("uuh", |w| {
                    w.uint(CARD.major);
                    w.uint(CARD.minor);
                    w.descriptor(0);
                });
                let session = "org.freedesktop.login1.Session";
                self.signal(session, "ResumeDevice", body, Some(&file("again")));
            }
            ("SwitchTo", _) => {
                assert_eq!(call.path, SEAT);
                self.answer(&call, "", |_| {});
            }
            ("AddMatch" | "TakeControl" | "ReleaseDevice" | "ReleaseControl", _) => {
                self.answer(&call, "", |_| {});
            }
            _ => self.refuse(&call),
        }
    }

    fn serve(mut self) -> Vec<String> {
        assert_eq!(self.line(), "\0AUTH EXTERNAL 31303030");
        let socket = self.socket.try_clone().unwrap();
        (&socket).write_all(b"OK fake\r\n").unwrap();
        assert_eq!(self.line(), "NEGOTIATE_UNIX_FD");
        (&socket).write_all(b"AGREE_UNIX_FD\r\n").unwrap();
        assert_eq!(self.line(), "BEGIN");
        loop {
            match message::length(&self.read).unwrap() {
                Some(length) if length <= self.read.len() => {
                    let one: Vec<u8> = self.read.drain(..length).collect();
                    self.call(message::parse(&one).unwrap());
                }
                _ => {
                    if !self.more() {
                        return self.heard;
                    }
                }
            }
        }
    }
}

fn logind(known: Known) -> (UnixStream, JoinHandle<Vec<String>>) {
    let (socket, bus, _) = told(known);
    (socket, bus)
}

/// The same, telling each call as it hears it.
fn told(known: Known) -> (UnixStream, JoinHandle<Vec<String>>, Receiver<String>) {
    let (ours, theirs) = UnixStream::pair().unwrap();
    theirs.set_read_timeout(Some(LIMIT)).unwrap();
    let (tell, calls) = channel();
    let fake = Fake {
        socket: theirs,
        known,
        read: Vec::new(),
        serial: 0,
        heard: Vec::new(),
        tell,
    };
    (ours, thread::spawn(move || fake.serve()), calls)
}

fn who() -> Whoami {
    Whoami {
        uid: 1000,
        pid: 42,
        session: Some("7".into()),
    }
}

/// The next news there is, however long within the limit.
fn news(session: &mut Session) -> Vec<News> {
    let start = Instant::now();
    let mut found = Vec::new();
    while found.is_empty() {
        session.hear(&mut found).unwrap();
        assert!(start.elapsed() < LIMIT, "no news");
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
    assert_eq!(session.vt().unwrap(), 3);
    let (first, paused) = session.take(CARD).unwrap();
    assert!(!paused);
    assert_eq!(content(File::from(first)), "first");
    let asked = news(&mut session);
    assert!(matches!(asked[..], [News::Stop(CARD, true)]), "{asked:?}");
    // logind says nothing more until it hears that we stopped.
    session.stopped(CARD).unwrap();
    let back = news(&mut session);
    let [News::Use(CARD, again)] = &back[..] else {
        panic!("{back:?}");
    };
    assert_eq!(content(File::from(again.try_clone().unwrap())), "again");
    session.switch_to(2).unwrap();
    drop(session);
    let heard = bus.join().unwrap();
    let taken = [
        "TakeControl",
        "Active",
        "VTNr",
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
    session.take(CARD).unwrap();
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
    assert!(session.take(CARD).is_err());
    drop(session);
    drop(bus.join().unwrap());
}
