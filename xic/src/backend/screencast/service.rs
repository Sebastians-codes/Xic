//! `xic portal`: the process that answers the desktop portal: it has the user
//! choose a monitor and shares it, and takes screenshots. xic starts it with a socket that may
//! capture as its `WAYLAND_DISPLAY`. A share that goes wrong ends alone.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use dbus::{Kind, Message};

use super::desk::{Act, Desk, FRONT, NAME, Response, Stream};
use super::screen::{Heard, Monitor, Screen};
use super::share::{Said, Share};
use super::shot::{Shot, Turned};
use super::tools;
use crate::backend::child::Child;
use crate::backend::cpu_time::monotonic;
use crate::backend::dbus::Bus;
use crate::backend::pipewire::socket_path;
use crate::backend::poll::PollSet;
use crate::config::CHOOSER;
use crate::log::Level;

const BUS: &str = "org.freedesktop.DBus";
/// Take the name from who has it, let others take it, and do not wait for it.
const NAME_FLAGS: u32 = 1 | 2 | 4;

/// How far a session has come.
enum Stage {
    /// Finding out what monitors there are.
    Looking(Screen),
    /// The user chooses; the answer comes through the socket.
    Choosing(Screen, Child, UnixStream),
    Sharing(Box<Share>),
}

struct Session {
    number: u64,
    pointer: bool,
    stage: Stage,
}

/// Where everything is, from the environment.
struct Places {
    wayland: PathBuf,
    pipewire: PathBuf,
    bus: PathBuf,
}

struct Service {
    places: Places,
    bus: Bus,
    desk: Desk,
    sessions: Vec<Session>,
    shots: Vec<Shot>,
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The session bus's socket: what `address` names, else the usual one.
fn session_bus(address: Option<&str>, runtime: Option<&str>) -> Option<PathBuf> {
    let named = address.and_then(|a| a.split(';').find_map(|one| one.strip_prefix("unix:path=")));
    match named.and_then(|path| path.split(',').next()) {
        Some(path) => Some(PathBuf::from(path)),
        None => runtime.map(|runtime| PathBuf::from(runtime).join("bus")),
    }
}

impl Places {
    fn find() -> io::Result<Self> {
        let runtime = variable("XDG_RUNTIME_DIR");
        let missing = |what: &str| io::Error::other(format!("no {what} to go to"));
        let display = variable("WAYLAND_DISPLAY").ok_or_else(|| missing("Wayland display"))?;
        let folder = PathBuf::from(runtime.clone().unwrap_or_default());
        let address = variable("DBUS_SESSION_BUS_ADDRESS");
        let bus = session_bus(address.as_deref(), runtime.as_deref());
        let remote = variable("PIPEWIRE_REMOTE");
        let pipewire = variable("PIPEWIRE_RUNTIME_DIR").or(runtime);
        Ok(Places {
            // A path replaces the folder.
            wayland: folder.join(display),
            pipewire: socket_path(remote.as_deref(), pipewire.as_deref())?,
            bus: bus.ok_or_else(|| missing("session bus"))?,
        })
    }
}

/// Logs in to the bus, takes our name there and finds who has the desktop
/// portal's; later owners the bus tells of by itself.
fn join(places: &Places) -> io::Result<(Bus, Option<String>)> {
    let uid = std::fs::metadata("/proc/self")?.uid();
    let mut bus = Bus::login(UnixStream::connect(&places.bus)?, uid)?;
    let to = |member: &str| Message::call(BUS, "/org/freedesktop/DBus", BUS, member);
    bus.call(to("Hello"))?;
    let rule = format!("type='signal',sender='{BUS}',interface='{BUS}'");
    bus.call(to("AddMatch").with("s", |w| w.string(&rule)))?;
    let asked = to("RequestName").with("su", |w| {
        w.string(NAME);
        w.uint(NAME_FLAGS);
    });
    let got = bus.call(asked)?.message.arguments().uint();
    if !matches!(got, Ok(1 | 4)) {
        return Err(io::Error::other("another holds the portal's name"));
    }
    // It is refused where nobody has it yet, as when the session starts.
    let owner = bus.call(to("GetNameOwner").with("s", |w| w.string(FRONT)));
    let owner = owner.ok().and_then(|got| {
        let owner = got.message.arguments().string().ok()?.to_owned();
        Some(owner)
    });
    Ok((bus, owner))
}

/// Runs until xic or the bus goes, or another takes our name.
pub fn run() -> io::Result<()> {
    let places = Places::find()?;
    // Never used: it hangs up when xic goes, and so do we.
    let xic = UnixStream::connect(&places.wayland)?;
    let (bus, front) = join(&places)?;
    let mut service = Service {
        places,
        bus,
        desk: Desk::for_front(front),
        sessions: Vec::new(),
        shots: Vec::new(),
    };
    crate::log!(Level::Info, "answering for screen sharing and screenshots");
    let mut polled = PollSet::default();
    loop {
        polled.clear();
        polled.watch(xic.as_fd(), false);
        polled.watch(service.bus.as_fd(), service.bus.unsent());
        service
            .sessions
            .iter()
            .for_each(|s| s.stage.watch(&mut polled));
        service.shots.iter().for_each(|s| s.watch(&mut polled));
        let now = monotonic();
        let due = service.sessions.iter().filter_map(|s| s.stage.due(now));
        let wait = due.min().map(|due| due.saturating_sub(now));
        // Heard while a call was waited for: there may be no more to read.
        let wait = if service.bus.waiting() {
            Some(Duration::ZERO)
        } else {
            wait
        };
        polled.wait(wait)?;
        if polled.readable(0) || !service.turn()? {
            return Ok(());
        }
    }
}

impl Stage {
    fn watch(&self, polled: &mut PollSet) {
        match self {
            Stage::Looking(screen) => polled.watch(screen.as_fd(), screen.unsent()),
            Stage::Choosing(screen, child, _) => {
                polled.watch(screen.as_fd(), screen.unsent());
                polled.watch(child.as_fd(), false);
            }
            Stage::Sharing(share) => share.watch(polled),
        }
    }

    fn due(&self, now: Duration) -> Option<Duration> {
        match self {
            Stage::Sharing(share) => share.due(now),
            _ => None,
        }
    }
}

/// The monitor an ended chooser named, if the user chose one.
fn chosen(answer: UnixStream, monitors: &[Monitor]) -> io::Result<Option<Monitor>> {
    let said = tools::answer(answer, tools::LONGEST)?;
    let said = String::from_utf8_lossy(&said);
    let found = monitors.iter().find(|m| m.name == said.trim());
    Ok(found.cloned())
}

/// What came of a session's turn.
enum Came {
    On(Box<Stage>),
    Refused(Response),
}

impl Service {
    /// Handles what has arrived. False once our name is another's.
    fn turn(&mut self) -> io::Result<bool> {
        self.bus.flush()?;
        let mut acts = Vec::new();
        while let Some(got) = self.bus.heard()? {
            let message = &got.message;
            let ours = |m: &Message| m.arguments().string().is_ok_and(|name| name == NAME);
            let lost = message.kind == Kind::Signal && message.member == "NameLost";
            if lost && message.sender == BUS && ours(message) {
                crate::log!(Level::Info, "another answers for screen sharing now");
                return Ok(false);
            }
            self.desk.hear(message, &mut acts);
        }
        self.act(acts)?;
        for session in std::mem::take(&mut self.sessions) {
            let (number, pointer) = (session.number, session.pointer);
            let mut acts = Vec::new();
            let came = self.go_on(session, &mut acts).unwrap_or_else(|error| {
                crate::log!(Level::Warn, "a share ended: {error}");
                Came::Refused(Response::Failed)
            });
            match came {
                Came::On(stage) => self.sessions.push(Session {
                    number,
                    pointer,
                    stage: *stage,
                }),
                Came::Refused(why) => self.desk.refused(number, why, &mut acts),
            }
            self.act(acts)?;
        }
        self.shoot()?;
        Ok(true)
    }

    /// Goes on with the still pictures.
    fn shoot(&mut self) -> io::Result<()> {
        let mut acts = Vec::new();
        for shot in std::mem::take(&mut self.shots) {
            let number = shot.number;
            match shot.turn() {
                Ok(Turned::On(shot)) => self.shots.push(shot),
                Ok(Turned::Over(got)) => self.desk.took(number, got, &mut acts),
                Err(error) => {
                    crate::log!(Level::Warn, "no picture: {error}");
                    self.desk.took(number, Err(Response::Failed), &mut acts);
                }
            }
        }
        self.act(acts)
    }

    fn act(&mut self, acts: Vec<Act>) -> io::Result<()> {
        let mut failed = Vec::new();
        for act in acts {
            match act {
                Act::Say(message) => drop(self.bus.send(*message)?),
                Act::End(number) => {
                    self.sessions.retain(|s| s.number != number);
                    self.shots.retain(|s| s.number != number);
                }
                Act::Take { shot, want } => match Shot::new(shot, want, std::env::temp_dir()) {
                    Ok(taking) => self.shots.push(taking),
                    Err(error) => {
                        crate::log!(Level::Warn, "no picture: {error}");
                        self.desk.took(shot, Err(Response::Failed), &mut failed);
                    }
                },
                Act::Share { session, pointer } => {
                    let opened = UnixStream::connect(&self.places.wayland).and_then(Screen::new);
                    match opened {
                        Ok(screen) => self.sessions.push(Session {
                            number: session,
                            pointer,
                            stage: Stage::Looking(screen),
                        }),
                        Err(error) => {
                            crate::log!(Level::Warn, "xic cannot be captured: {error}");
                            self.desk.refused(session, Response::Failed, &mut failed);
                        }
                    }
                }
            }
        }
        // Only messages and ends come of a refusal.
        match failed.is_empty() {
            true => Ok(()),
            false => self.act(failed),
        }
    }

    fn go_on(&mut self, session: Session, acts: &mut Vec<Act>) -> io::Result<Came> {
        let on = |stage| Came::On(Box::new(stage));
        let (number, pointer) = (session.number, session.pointer);
        let stage = match session.stage {
            Stage::Looking(mut screen) => {
                screen.read()?;
                if screen.hear() != Some(Heard::Monitors) {
                    return Ok(on(Stage::Looking(screen)));
                }
                let (child, answer) = tools::ask(&CHOOSER)?;
                Stage::Choosing(screen, child, answer)
            }
            Stage::Choosing(mut screen, mut child, answer) => {
                screen.read()?;
                if !child.has_ended() {
                    return Ok(on(Stage::Choosing(screen, child, answer)));
                }
                let Some(monitor) = chosen(answer, screen.monitors())? else {
                    return Ok(Came::Refused(Response::Cancelled));
                };
                crate::log!(Level::Info, "sharing {}", monitor.name);
                let pipewire = UnixStream::connect(&self.places.pipewire)?;
                Stage::Sharing(Box::new(Share::new(screen, monitor, pointer, pipewire)?))
            }
            Stage::Sharing(mut share) => {
                let mut said = Vec::new();
                share.turn(monotonic(), &mut said)?;
                for one in said {
                    match one {
                        Said::Over => return Ok(Came::Refused(Response::Failed)),
                        Said::Named(node) => {
                            let monitor = share.monitor();
                            let stream = Stream {
                                node,
                                position: monitor.position,
                                size: monitor.size,
                            };
                            self.desk.started(number, stream, acts);
                        }
                    }
                }
                Stage::Sharing(share)
            }
        };
        Ok(on(stage))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn the_session_bus_is_where_it_is_said_to_be() {
        let bus = |address, runtime| session_bus(address, runtime);
        let run = Some("/run/user/1");
        let expected = |path: &str| Some(PathBuf::from(path));
        assert_eq!(bus(None, run), expected("/run/user/1/bus"));
        let address = Some("tcp:host=a;unix:path=/tmp/b,guid=1");
        assert_eq!(bus(address, run), expected("/tmp/b"));
        assert_eq!(bus(Some("unix:abstract=x"), None), None);
    }

    fn answered(said: &str) -> Option<Monitor> {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(said.as_bytes()).unwrap();
        let named = |name: &str| {
            let mut monitor = Monitor::default();
            name.clone_into(&mut monitor.name);
            monitor
        };
        // The other end stays open: it is not waited for.
        chosen(ours, &[named("DP-1"), named("DP-11")]).unwrap()
    }

    #[test]
    fn accepts_the_monitor_a_chooser_names() {
        assert_eq!(answered("DP-11\n").unwrap().name, "DP-11");
    }

    #[test]
    fn rejects_no_choice_and_monitors_there_are_not() {
        assert_eq!(answered(""), None);
        assert_eq!(answered("DP-2\n"), None);
    }
}
