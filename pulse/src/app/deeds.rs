//! What can be done to a program: ending it, having it stand still, holding it back, and going to
//! its window.

use std::io;
use std::sync::Arc;

use qxtui::core::{Toast, ToastKind};

use super::errand::{Errand, much};
use super::list::Row;
use super::offer::Answer;
use super::{Msg, Pulse};
use crate::about::Question;
use crate::body::{KERNEL, Part};
use crate::end::{How, Target};

/// Without these the screen stands still, and nobody could have them go on.
const SCREEN: [&str; 16] = [
    "pulse",
    "xic",
    "xiq",
    "hyq",
    "systemd",
    "dbus-broker",
    "dbus-broker-launch",
    "dbus-daemon",
    "pipewire",
    "wireplumber",
    "Xwayland",
    "xwayland-satellite",
    "niri",
    "Hyprland",
    "kwin_wayland",
    "gnome-shell",
];
/// What a program may be given at most, in hundredths of a thread.
const LIMITS: [u32; 4] = [200, 100, 50, 25];

/// The processes of a program, or the one that was chosen of it.
struct Found<'a> {
    name: Arc<str>,
    /// One's own, and how many belong to others.
    mine: Vec<&'a Part>,
    others: usize,
}

fn targets(parts: &[&Part]) -> Vec<Target> {
    parts.iter().map(|part| (part.pid, part.started)).collect()
}

impl Pulse {
    /// The program of a row, if something can be done to it; else why not.
    fn found(&self, row: &Row) -> Result<Found<'_>, String> {
        if self.then.is_some() {
            return Err("this is the past: only what runs now can be changed".to_owned());
        }
        let (name, pid) = match row {
            Row::Load(name) => (name, None),
            Row::Part(name, pid) => (name, Some(*pid)),
        };
        let Some(load) = self.load(name).filter(|load| load.is_program()) else {
            let who = if &**name == KERNEL { "these are the kernel's own" } else { "it is gone" };
            return Err(format!("{who}: nothing can be done to it"));
        };
        let parts = load.parts.iter().filter(|part| pid.is_none_or(|pid| pid == part.pid));
        let (mine, others): (Vec<_>, Vec<_>) = parts.partition(|part| part.mine);
        if mine.is_empty() {
            return Err("it belongs to the system, not to you".to_owned());
        }
        Ok(Found { name: name.clone(), mine, others: others.len() })
    }

    /// Without it all of the screen would stand still or crawl.
    fn keeps_the_screen(&self, found: &Found<'_>) -> bool {
        let around =
            |part: &&Part| u32::try_from(part.pid).is_ok_and(|pid| self.line.contains(&pid));
        SCREEN.contains(&&*found.name) || found.mine.iter().any(around)
    }

    fn found_harmless(&self, row: &Row) -> Result<Found<'_>, String> {
        let found = self.found(row)?;
        if self.keeps_the_screen(&found) {
            return Err("it keeps this screen going".to_owned());
        }
        Ok(found)
    }

    /// What can be done with what a row is of, and what there is to know about that.
    pub(super) fn deeds(&self, row: &Row) -> (Vec<Answer>, String) {
        let found = match self.found(row) {
            Ok(found) => found,
            // nobody asks for that in the past
            Err(_) if self.then.is_some() => return (Vec::new(), String::new()),
            Err(why) => return (Vec::new(), why),
        };
        let deed = |words, key, what| Answer::new(words, key, Msg::Deed(what));
        let mut answers = vec![deed("show window", 'w', 'w')];
        if !self.keeps_the_screen(&found) {
            answers.push(match found.mine.iter().all(|part| part.paused) {
                true => deed("go on", 'g', 'p'),
                false => deed("pause", 'p', 'p'),
            });
            answers.push(deed("hold back", 'l', 'l'));
        }
        answers.push(deed("end it", 'e', 'x'));
        (answers, String::new())
    }

    /// Asks before anything is ended.
    pub(super) fn ask_end(&mut self, row: Row) -> Result<(), String> {
        let Found { name, mine, others } = self.found(&row)?;
        let targets = targets(&mine);
        let what = match targets.len() {
            1 => "what was not saved may be lost".to_owned(),
            n => format!("{n} processes; what was not saved may be lost"),
        };
        let others = match others {
            0 => String::new(),
            1 => "; one more belongs to the system and stays".to_owned(),
            others => format!("; {others} more belong to the system and stay"),
        };
        let end = |how| Msg::End(targets.clone(), name.clone(), how);
        let answers = vec![
            Answer::new("yes, end it", 'y', end(How::Ask)),
            Answer::new("force it", 'f', end(How::Force)),
        ];
        self.inquire(row, "end it?", answers, what + &others);
        Ok(())
    }

    /// Has a program stand still, or go on if it does.
    pub(super) fn pause(&mut self, row: &Row) -> Result<(), String> {
        let Found { name, mine, .. } = self.found_harmless(row)?;
        let how = if mine.iter().all(|part| part.paused) { How::Resume } else { How::Pause };
        let targets = targets(&mine);
        self.signal(&targets, &name, how);
        Ok(())
    }

    /// Asks how much a program may have.
    pub(super) fn ask_hold(&mut self, row: Row) -> Result<(), String> {
        let Found { name, mine, .. } = self.found_harmless(&row)?;
        let (targets, limit) = (targets(&mine), mine.iter().find_map(|part| part.limit));
        let words = match limit {
            Some(limit) => format!("it gets at most {} now", much(limit)),
            None => "it goes on, but slower".to_owned(),
        };
        let hold = |limit| Msg::Hold(name.clone(), targets.clone(), limit);
        let choices = LIMITS.into_iter().filter(|more| Some(*more) != limit);
        let mut answers: Vec<_> = choices
            .map(|more| {
                let (words, key) = match more {
                    25 => ("a quarter", 'a'),
                    50 => ("half a thread", 'h'),
                    100 => ("one thread", 'o'),
                    _ => ("two threads", 't'),
                };
                Answer::new(words, key, hold(Some(more)))
            })
            .collect();
        if limit.is_some() {
            answers.insert(0, Answer::new("what it likes", 'w', hold(None)));
        }
        self.inquire(row, "it may have", answers, words);
        Ok(())
    }

    /// Goes to the window of a program.
    pub(super) fn visit_window(&mut self, row: Row) -> Result<(), String> {
        let (Row::Load(name) | Row::Part(name, _)) = row;
        let question = self.question(&name, None).ok_or("it does not run any more")?;
        (self.courier)(Errand::Window(question));
        Ok(())
    }

    /// Who a program is now, or the one process of it that is meant, whatever is shown.
    pub(super) fn question(&self, name: &Arc<str>, only: Option<i32>) -> Option<Question> {
        let load = self.live().0.loads.iter().find(|load| load.name == *name)?;
        let parts = load.parts.iter().filter(|part| only.is_none_or(|pid| pid == part.pid));
        let targets: Vec<Target> = parts.map(|part| (part.pid, part.started)).collect();
        (!targets.is_empty()).then(|| Question { name: name.clone(), targets, only })
    }

    pub(super) fn signal(&mut self, targets: &[Target], name: &str, how: How) {
        let failed = targets.iter().filter_map(|&target| (self.ender)(target, how).err());
        let failed: Vec<io::Error> = failed.collect();
        let (kind, text) = match failed.first() {
            None => {
                let done = match how {
                    How::Ask => "was asked to end",
                    How::Force => "was ended",
                    How::Pause => "stands still until you press p again",
                    How::Resume => "goes on",
                };
                (ToastKind::Success, format!("{name} {done}"))
            }
            Some(why) => {
                let what = match how {
                    How::Ask | How::Force => "be ended",
                    How::Pause => "be paused",
                    How::Resume => "go on",
                };
                (ToastKind::Error, format!("{name} could not {what}: {why}"))
            }
        };
        self.say(Toast { kind, text, ..Toast::default() });
    }
}
