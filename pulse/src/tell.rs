//! Telling others: xiq how the heart beats, for the one in its bar, and whoever sits at the
//! machine what is wrong with it.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::diagnosis::{Finding, Kind, Watch};
use crate::heart::Drive;
use crate::record::{Frame, Reading, Shared};
use crate::session::Book;
use crate::words::{bytes, long};
use crate::xic;

/// Seconds for which something has to be well before it is told of again.
const WELL: f64 = 3600.0;
/// Minutes after which a process that keeps a thread busy is worth a word to somebody who does
/// not look: many a long job is done by then.
const STUCK: usize = 20;

/// The control socket of xiq, which hears what xic's does not need to know, as `variable` answers
/// for the environment.
pub fn socket(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |name| variable(name).filter(|value| !value.is_empty());
    let (folder, display) = (set("XDG_RUNTIME_DIR")?, set("WAYLAND_DISPLAY")?);
    // a display may be the path of its socket
    let display = display.rsplit('/').next()?;
    Some(Path::new(&folder).join(format!("xiq-{display}.sock")))
}

/// How the heart beats, as xiq is told it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    /// The process that says it: of two that are open, xiq follows one.
    pub from: u32,
    pub drive: Drive,
    /// A beat begins now, and the next one after so many seconds. Without it nobody sees this
    /// heart, and xiq makes the beats.
    pub gap: Option<f32>,
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Drive { rate, tall, uneven } = self.drive;
        write!(f, "heart {} {rate:.1} {tall:.2} {uneven:.2}", self.from)?;
        self.gap.map_or(Ok(()), |gap| write!(f, " {gap:.3}"))
    }
}

/// Something one should know of without looking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// It can't wait until a game is over.
    pub urgent: bool,
    pub title: String,
    pub body: String,
}

impl Warning {
    /// Only what is a problem: what is merely loud, or stutters, is seen without a word.
    fn of(finding: &Finding) -> Option<Self> {
        let name = &finding.name;
        let (title, body) = match finding.kind {
            Kind::Full(left) => (
                "Memory is nearly full".to_owned(),
                format!("{} left. {name} holds the most of it.", bytes(left)),
            ),
            Kind::Fever(heat, minutes) => (
                "The processor runs hot".to_owned(),
                format!("{heat:.0}° for {}, mostly from {name}.", long(minutes)),
            ),
            Kind::Stuck(minutes) if minutes >= STUCK => (
                format!("{name} may be stuck"),
                format!("It has kept a whole thread busy for {}.", long(minutes)),
            ),
            Kind::Grows(more, minutes) => (
                format!("{name} takes more and more memory"),
                format!("{} more in {}.", bytes(more), long(minutes)),
            ),
            Kind::Stuck(_) | Kind::Loud(..) | Kind::Stutters(_) | Kind::Restless(..) => {
                return None;
            }
        };
        Some(Self { urgent: matches!(finding.kind, Kind::Full(_)), title, body })
    }
}

/// Says each thing once, and again only after it was well for a while.
#[derive(Debug, Default)]
pub struct Bell {
    /// What was told, and when it was last so.
    told: HashMap<(u8, Arc<str>), f64>,
}

impl Bell {
    /// What is to be told of these, found at `now`.
    pub fn hear(&mut self, findings: &[Finding], now: f64) -> Vec<Warning> {
        self.told.retain(|_, last| now - *last < WELL);
        let of = |finding: &Finding| {
            let warning = Warning::of(finding)?;
            let what = match finding.kind {
                // these are the machine's, whoever is to blame just then
                Kind::Full(_) => (0, "".into()),
                Kind::Fever(..) => (1, "".into()),
                Kind::Grows(..) => (2, finding.name.clone()),
                _ => (3, finding.name.clone()),
            };
            self.told.insert(what, now).is_none().then_some(warning)
        };
        findings.iter().filter_map(of).collect()
    }
}

/// Tells of each frame that is recorded what there is to tell.
pub struct Teller {
    watch: Watch,
    bell: Bell,
    book: Book,
    xiq: Option<PathBuf>,
}

impl Teller {
    /// It knows the day recorded in `folder`, and does not tell of it.
    pub fn new(folder: &Path, variable: impl Fn(&str) -> Option<String>) -> Self {
        let (mut watch, mut bell, mut last) = (Watch::default(), Bell::default(), 0.0);
        let mut reading = Reading::new(folder.to_owned(), Shared::default());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0.0, |now| now.as_secs_f64());
        // a game that was over while nobody wrote it down is written now
        let mut book = Book::open(folder);
        // what can't be read is not known: then it has to see for itself
        let _ = reading.look(now, |frame| {
            watch.take(frame);
            let _ = book.write(frame);
            last = frame.at;
        });
        bell.hear(&watch.findings(), last);
        Self { watch, bell, book, xiq: socket(variable) }
    }

    pub fn hear(&mut self, frame: &Frame) {
        if let Some(xiq) = &self.xiq {
            let said = Said { from: std::process::id(), drive: frame.drive(), gap: None };
            let _ = xic::ask(xiq, &said.to_string());
        }
        let _ = self.book.write(frame);
        if self.watch.take(frame) {
            for warning in self.bell.hear(&self.watch.findings(), frame.at) {
                ring(warning, self.xiq.clone());
            }
        }
    }
}

/// Shows it as a notification. A click on it goes to pulse, where there is an xiq that can.
fn ring(warning: Warning, xiq: Option<PathBuf>) {
    let mut command = Command::new("notify-send");
    command.args(["--app-name=pulse", "--icon=pulse", "--hint=string:desktop-entry:pulse"]);
    command.arg(if warning.urgent { "--urgency=critical" } else { "--urgency=normal" });
    if xiq.as_ref().is_some_and(|xiq| xiq.exists()) {
        command.arg("--action=default=Show");
    }
    command.arg("--").args([warning.title, warning.body]);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    // it runs for as long as the notification is there, which may be hours
    let wait = move || {
        let clicked = command.output().is_ok_and(|said| said.stdout.starts_with(b"default"));
        if let Some(xiq) = xiq.filter(|_| clicked) {
            let _ = xic::ask(&xiq, "pulse");
        }
    };
    let _ = std::thread::Builder::new().name("pulse-ring".into()).spawn(wait);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, kind: Kind) -> Finding {
        Finding { name: name.into(), kind, with: None }
    }

    #[test]
    fn the_heart_is_said_in_a_line() {
        let drive = Drive { rate: 63.44, tall: 0.5, uneven: 0.126 };
        let said = Said { from: 7, drive, gap: Some(0.9458) };
        assert_eq!(said.to_string(), "heart 7 63.4 0.50 0.13 0.946");
        assert_eq!(Said { gap: None, ..said }.to_string(), "heart 7 63.4 0.50 0.13");
    }

    #[test]
    fn xiq_is_the_one_of_the_display() {
        let of = |display: &str| {
            let set = [("XDG_RUNTIME_DIR", "/run/me"), ("WAYLAND_DISPLAY", display)];
            socket(|name| set.iter().find(|(key, _)| *key == name).map(|(_, v)| (*v).to_owned()))
        };
        assert_eq!(of("wayland-1"), Some("/run/me/xiq-wayland-1.sock".into()));
        assert_eq!(of("/run/me/wayland-1"), of("wayland-1"));
        assert_eq!(of(""), None);
    }

    #[test]
    fn a_problem_is_told_once_and_again_only_after_it_was_well() {
        let mut bell = Bell::default();
        let mut at =
            |minute: u32, findings: &[Finding]| bell.hear(findings, f64::from(minute) * 60.0).len();
        let full = |name| found(name, Kind::Full(1 << 29));
        assert_eq!(at(0, &[full("a")]), 1);
        // another one holds the most by now: the memory is as full as before
        assert_eq!((1..200).map(|minute| at(minute, &[full("b")])).sum::<usize>(), 0);
        assert_eq!(at(230, &[full("a")]), 0, "it was well for half an hour only");
        assert_eq!(at(300, &[full("a")]), 1);
        // of programs, each is told
        let grows = |name| found(name, Kind::Grows(1 << 30, 60));
        assert_eq!(at(301, &[grows("a"), grows("b"), full("a")]), 2);
    }

    #[test]
    fn only_problems_are_told_and_only_a_full_memory_can_not_wait() {
        let told = |kind| Bell::default().hear(&[found("make", kind)], 0.0).pop();
        for kind in [Kind::Loud(40.0, 2.0), Kind::Stutters(9), Kind::Restless(3.0, 200)] {
            assert_eq!(told(kind), None, "{kind:?}");
        }
        assert_eq!(told(Kind::Stuck(12)), None, "it may be at work");
        let stuck = told(Kind::Stuck(20)).unwrap();
        assert_eq!(stuck.title, "make may be stuck");
        assert_eq!(stuck.body, "It has kept a whole thread busy for 20 min.");
        let full = told(Kind::Full(600 << 20)).unwrap();
        assert!(full.urgent && !stuck.urgent);
        assert_eq!(full.body, "600 MB left. make holds the most of it.");
    }
}
