//! The desk the desktop portal comes to: what it asks over the message bus
//! about sharing screens and taking pictures of them, and what it is answered. Pure: messages in, what
//! is to be done out.

mod shots;

use dbus::message::NO_REPLY;
use dbus::write::Writer;
use dbus::{Kind, Malformed, Message};

use super::screen::Wanted;
use shots::{SHOT, Shot};
pub use shots::{Taken, Want};

pub const NAME: &str = "org.freedesktop.impl.portal.desktop.xic";
const PATH: &str = "/org/freedesktop/portal/desktop";
const CAST: &str = "org.freedesktop.impl.portal.ScreenCast";
const SESSION: &str = "org.freedesktop.impl.portal.Session";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PEER: &str = "org.freedesktop.DBus.Peer";
const BUS: &str = "org.freedesktop.DBus";
/// The desktop portal itself, which programs ask and which asks the user:
/// the one that is to ask us.
pub const FRONT: &str = "org.freedesktop.portal.Desktop";

/// The most sessions open at once.
const MOST_SESSIONS: usize = 16;

/// What can be shared.
const MONITORS: u32 = 1;
const WINDOWS: u32 = 2;
/// How the pointer may be shown: not at all, or in the picture.
const HIDDEN: u32 = 1;
const EMBEDDED: u32 = 2;

/// What the interface says of itself, by name.
const FACTS: [(&str, u32); 3] = [
    ("AvailableSourceTypes", MONITORS | WINDOWS),
    ("AvailableCursorModes", HIDDEN | EMBEDDED),
    ("version", 5),
];

/// How a request went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Response {
    Done = 0,
    Cancelled = 1,
    Failed = 2,
}

/// What is being shared, as viewers are told of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stream {
    pub node: u32,
    /// A monitor's; a window has none.
    pub position: Option<(i32, i32)>,
    pub size: (i32, i32),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Act {
    Say(Box<Message>),
    /// Have the user pick something `wanted` and share it, then
    /// [`Desk::started`] or [`Desk::refused`].
    Share {
        session: u64,
        pointer: bool,
        wanted: Wanted,
    },
    /// Take a still picture, then [`Desk::took`].
    Take {
        shot: u64,
        want: Want,
    },
    /// Nobody watches or waits for this one any more.
    End(u64),
}

/// A call to be answered later.
#[derive(Debug)]
struct Pending {
    serial: u32,
    sender: String,
    /// Where the asker may take it back.
    request: String,
    quiet: bool,
}

impl Pending {
    fn of(call: &Message, request: String) -> Self {
        Pending {
            serial: call.serial,
            sender: call.sender.clone(),
            request,
            quiet: call.flags & NO_REPLY != 0,
        }
    }

    fn answer(self, response: Response, acts: &mut Vec<Act>, results: impl FnOnce(&mut Writer)) {
        if self.quiet {
            return;
        }
        let to = Message {
            kind: Kind::Return,
            flags: NO_REPLY,
            reply_serial: Some(self.serial),
            destination: self.sender,
            ..Message::default()
        };
        acts.push(Act::Say(Box::new(respond(to, response, results))));
    }
}

#[derive(Debug)]
struct Session {
    number: u64,
    path: String,
    /// Who opened it.
    owner: String,
    pointer: bool,
    /// What it may be of, as the interface has it.
    types: u32,
    started: bool,
    starting: Option<Pending>,
}

#[derive(Debug, Default)]
pub struct Desk {
    /// Who has [`FRONT`] on the bus, by the name only the bus gives.
    front: Option<String>,
    sessions: Vec<Session>,
    shots: Vec<Shot>,
    /// Sessions and shots so far, which number them.
    made: u64,
}

fn answer(call: &Message) -> Message {
    Message {
        kind: Kind::Return,
        flags: NO_REPLY,
        reply_serial: Some(call.serial),
        destination: call.sender.clone(),
        ..Message::default()
    }
}

fn fault(call: &Message, name: &str, why: &str) -> Message {
    Message {
        kind: Kind::Error,
        error: format!("org.freedesktop.DBus.Error.{name}"),
        ..answer(call)
    }
    .with("s", |w| w.string(why))
}

/// A response and results to go with it.
fn respond(to: Message, response: Response, results: impl FnOnce(&mut Writer)) -> Message {
    to.with("ua{sv}", |w| {
        w.uint(response as u32);
        w.array(8, results);
    })
}

fn entry(w: &mut Writer, key: &str, signature: &str, value: impl FnOnce(&mut Writer)) {
    w.structure(|w| {
        w.string(key);
        w.variant(signature, value);
    });
}

/// The options of a `SelectSources` that concern us.
struct Options {
    types: u32,
    cursor: u32,
}

/// The handles a call begins with, and its session's.
fn handles(call: &Message) -> Result<(String, String), Malformed> {
    let mut read = call.arguments();
    Ok((read.string()?.to_owned(), read.string()?.to_owned()))
}

fn options(call: &Message) -> Result<Options, Malformed> {
    let mut read = call.arguments();
    for _ in 0..3 {
        read.string()?;
    }
    let mut found = Options {
        types: MONITORS,
        cursor: HIDDEN,
    };
    let mut all = read.array(b'{')?;
    while !all.is_empty() {
        all.pad(8)?;
        let (key, signature) = (all.string()?, all.variant()?);
        match (key, signature) {
            ("types", "u") => found.types = all.uint()?,
            ("cursor_mode", "u") => found.cursor = all.uint()?,
            _ => all.skip(signature)?,
        }
    }
    Ok(found)
}

impl Desk {
    /// A desk for whoever has [`FRONT`] now, if anyone.
    pub fn for_front(front: Option<String>) -> Self {
        Desk {
            front,
            ..Desk::default()
        }
    }

    /// Takes in a message from the bus.
    pub fn hear(&mut self, message: &Message, acts: &mut Vec<Act>) {
        match message.kind {
            Kind::Call => {
                let quiet = message.flags & NO_REPLY != 0;
                let answered = self.called(message, acts);
                let wrong = |_| fault(message, "InvalidArgs", "not what this takes");
                if let Some(reply) = answered.unwrap_or_else(|e| Some(wrong(e)))
                    && !quiet
                {
                    acts.push(Act::Say(Box::new(reply)));
                }
            }
            Kind::Signal if message.sender == BUS && message.member == "NameOwnerChanged" => {
                self.passed(message, acts);
            }
            _ => {}
        }
    }

    /// The answer to a call; none for one to be answered later.
    fn called(
        &mut self,
        call: &Message,
        acts: &mut Vec<Act>,
    ) -> Result<Option<Message>, Malformed> {
        let own = call.path == PATH;
        // The desktop portal asks the user first; whoever comes here by
        // themselves has asked nobody. What there is may be read by all: the
        // portal does so before it has its name.
        let shows = [CAST, SHOT].contains(&call.interface.as_str());
        if shows && self.front.as_ref() != Some(&call.sender) {
            let why = "only the desktop portal may ask this";
            return Ok(Some(fault(call, "AccessDenied", why)));
        }
        let reply = match (call.interface.as_str(), call.member.as_str()) {
            (CAST, _) if own && !call.signature.starts_with("oos") => Err(Malformed("arguments"))?,
            (CAST, "CreateSession") if own => self.create(call)?,
            (CAST, "SelectSources") if own => self.select(call, acts)?,
            (CAST, "Start") if own => return self.start(call, acts),
            (SHOT, "Screenshot" | "PickColor") if own && call.signature == "ossa{sv}" => {
                return self.take(call, acts);
            }
            (PROPERTIES, "Get") if own && call.signature == "ss" => property(call)?,
            (PROPERTIES, "GetAll") if own && call.signature == "s" => {
                let facts = facts(call.arguments().string()?);
                answer(call).with("a{sv}", |w| {
                    w.array(8, |w| {
                        for (name, value) in facts {
                            entry(w, name, "u", |w| w.uint(*value));
                        }
                    });
                })
            }
            (PEER, "Ping") => answer(call),
            (SESSION, "Close") => self.close(call, acts),
            (REQUEST, "Close") => self.take_back(call, acts),
            _ => fault(call, "UnknownMethod", "nothing here does that"),
        };
        Ok(Some(reply))
    }

    fn find(&mut self, path: &str, owner: &str) -> Option<&mut Session> {
        let mut all = self.sessions.iter_mut();
        all.find(|s| s.path == path && s.owner == owner)
    }

    fn create(&mut self, call: &Message) -> Result<Message, Malformed> {
        let (_, path) = handles(call)?;
        let taken = self.sessions.iter().any(|s| s.path == path);
        if taken || self.sessions.len() >= MOST_SESSIONS {
            return Ok(respond(answer(call), Response::Failed, |_| {}));
        }
        self.made += 1;
        self.sessions.push(Session {
            number: self.made,
            path,
            owner: call.sender.clone(),
            pointer: false,
            types: MONITORS,
            started: false,
            starting: None,
        });
        let name = format!("xic{}", self.made);
        Ok(respond(answer(call), Response::Done, |w| {
            entry(w, "session_id", "s", |w| w.string(&name));
        }))
    }

    fn select(&mut self, call: &Message, acts: &mut Vec<Act>) -> Result<Message, Malformed> {
        let (_, path) = handles(call)?;
        let wanted = options(call)?;
        let fine =
            wanted.types & (MONITORS | WINDOWS) != 0 && [HIDDEN, EMBEDDED].contains(&wanted.cursor);
        let response = match self.find(&path, &call.sender) {
            Some(session) if fine && !session.started => {
                (session.pointer, session.types) = (wanted.cursor == EMBEDDED, wanted.types);
                Response::Done
            }
            Some(session) => {
                let number = session.number;
                self.end(number, acts);
                Response::Failed
            }
            None => Response::Failed,
        };
        Ok(respond(answer(call), response, |_| {}))
    }

    fn start(&mut self, call: &Message, acts: &mut Vec<Act>) -> Result<Option<Message>, Malformed> {
        let (request, path) = handles(call)?;
        let app = {
            let mut read = call.arguments();
            read.string().and(read.string())?;
            read.string()?.to_owned()
        };
        let session = self.find(&path, &call.sender).filter(|s| !s.started);
        let Some(session) = session else {
            return Ok(Some(respond(answer(call), Response::Failed, |_| {})));
        };
        session.started = true;
        session.starting = Some(Pending::of(call, request));
        acts.push(Act::Share {
            session: session.number,
            pointer: session.pointer,
            wanted: Wanted {
                screens: session.types & MONITORS != 0,
                windows: session.types & WINDOWS != 0,
                app,
            },
        });
        Ok(None)
    }

    fn close(&mut self, call: &Message, acts: &mut Vec<Act>) -> Message {
        let found = self.find(&call.path, &call.sender).map(|s| s.number);
        let Some(number) = found else {
            return fault(call, "UnknownObject", "no such session");
        };
        self.reply(number, Response::Cancelled, None, acts);
        self.sessions.retain(|s| s.number != number);
        acts.push(Act::End(number));
        answer(call)
    }

    /// The asker no longer waits for a start.
    fn take_back(&mut self, call: &Message, acts: &mut Vec<Act>) -> Message {
        let theirs = |p: &Pending| p.request == call.path && p.sender == call.sender;
        if self.untake(theirs, acts) {
            return answer(call);
        }
        let waits = |s: &&Session| s.starting.as_ref().is_some_and(theirs);
        let Some(number) = self.sessions.iter().find(waits).map(|s| s.number) else {
            return fault(call, "UnknownObject", "no such request");
        };
        self.reply(number, Response::Cancelled, None, acts);
        self.end(number, acts);
        answer(call)
    }

    /// Answers the start that waits in session `number`.
    fn reply(
        &mut self,
        number: u64,
        response: Response,
        stream: Option<Stream>,
        acts: &mut Vec<Act>,
    ) {
        let session = self.sessions.iter_mut().find(|s| s.number == number);
        let Some(pending) = session.and_then(|s| s.starting.take()) else {
            return;
        };
        pending.answer(response, acts, |w| {
            if let Some(stream) = stream {
                entry(w, "streams", "a(ua{sv})", |w| streams(w, stream));
                // Asked again each time: nothing is kept.
                entry(w, "persist_mode", "u", |w| w.uint(0));
            }
        });
    }

    /// What the user picked for the session is shared.
    pub fn started(&mut self, number: u64, stream: Stream, acts: &mut Vec<Act>) {
        self.reply(number, Response::Done, Some(stream), acts);
    }

    /// Nothing is or stays shared in this session: it is over.
    pub fn refused(&mut self, number: u64, why: Response, acts: &mut Vec<Act>) {
        self.reply(number, why, None, acts);
        self.end(number, acts);
    }

    /// Ends a session from our side and says so.
    fn end(&mut self, number: u64, acts: &mut Vec<Act>) {
        let Some(at) = self.sessions.iter().position(|s| s.number == number) else {
            return;
        };
        let gone = self.sessions.remove(at);
        acts.push(Act::End(number));
        acts.push(Act::Say(Box::new(Message {
            kind: Kind::Signal,
            destination: gone.owner,
            path: gone.path,
            interface: SESSION.into(),
            member: "Closed".into(),
            ..Message::default()
        })));
    }

    /// A name on the bus has another owner. Of someone who left it, the
    /// sessions are over.
    fn passed(&mut self, signal: &Message, acts: &mut Vec<Act>) {
        let read = || {
            let mut read = signal.arguments();
            let (name, _, new) = (read.string()?, read.string()?, read.string()?);
            Ok::<_, Malformed>((name, new))
        };
        if signal.signature != "sss" {
            return;
        }
        let Ok((name, new)) = read() else { return };
        if name == FRONT {
            self.front = Some(new.to_owned()).filter(|new| !new.is_empty());
        }
        if !new.is_empty() {
            return;
        }
        self.untake(|p| p.sender == name, acts);
        self.sessions.retain(|session| {
            let gone = session.owner == name;
            if gone {
                acts.push(Act::End(session.number));
            }
            !gone
        });
    }
}

fn streams(w: &mut Writer, stream: Stream) {
    let pair = |w: &mut Writer, (a, b): (i32, i32)| {
        w.structure(|w| {
            w.int(a);
            w.int(b);
        });
    };
    w.array(8, |w| {
        w.structure(|w| {
            w.uint(stream.node);
            w.array(8, |w| {
                if let Some(at) = stream.position {
                    entry(w, "position", "(ii)", |w| pair(w, at));
                }
                entry(w, "size", "(ii)", |w| pair(w, stream.size));
                let kind = stream.position.map_or(WINDOWS, |_| MONITORS);
                entry(w, "source_type", "u", |w| w.uint(kind));
            });
        });
    });
}

fn facts(interface: &str) -> &'static [(&'static str, u32)] {
    match interface {
        CAST => &FACTS,
        SHOT => &shots::FACTS,
        _ => &[],
    }
}

fn property(call: &Message) -> Result<Message, Malformed> {
    let mut read = call.arguments();
    let (interface, name) = (read.string()?, read.string()?);
    let found = facts(interface).iter().find(|(known, _)| *known == name);
    Ok(match found {
        Some((_, value)) => answer(call).with("v", |w| w.variant("u", |w| w.uint(*value))),
        None => fault(call, "UnknownProperty", "no such property"),
    })
}

#[cfg(test)]
mod tests;
