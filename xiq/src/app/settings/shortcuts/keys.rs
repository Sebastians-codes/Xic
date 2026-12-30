//! Who has which key: xic's binds with what the user changed about them, the
//! settings that say a key, the soundboard's sounds and the user's commands.
//! One key is of one thing. Pure.

use super::list::{list, Home};
use crate::services::commands::Command;
use crate::services::compositor::Setting;

pub const BINDS: &str = "binds";
/// The settings that say a key.
const SET: [&str; 3] = ["record-key", "clip-key", "sound-key"];
const NONE: &str = "none";
/// What xic calls a key that it tells the shell of.
const SHELL: &str = "shell";
/// No longer than xic takes it.
const MOST: usize = 3500;

/// What a key is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Who {
    /// Something xic does, by its name.
    Does(String),
    /// What has a setting for its key, by its name.
    Set(String),
    /// A sound of the soundboard; none: what stops them all.
    Sound(Option<u32>),
    /// A command of the user's.
    Own(u32),
}

/// Something that says its key itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Holder {
    pub who: Who,
    pub name: String,
    pub key: Option<String>,
    /// The key it has as it comes.
    pub usual: Option<String>,
}

/// A sound that has a key: which it is, that key and its name.
pub type Sound = (Option<u32>, String, String);

/// `who` gets the key `to`, and gives up `from`.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub who: Who,
    pub from: Option<String>,
    pub to: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keys {
    /// What the user has keys do instead; none: nothing xic does.
    changed: Vec<(String, Option<String>)>,
    pub holders: Vec<Holder>,
}

impl Keys {
    /// As xic, the soundboard and the user's commands have them.
    pub fn new(told: &[Setting], sounds: &[Sound], commands: &[Command]) -> Self {
        let value = |name: &str| told.iter().find(|s| s.name == name);
        let key = |text: &str| Some(text).filter(|k| !k.is_empty() && *k != NONE).map(String::from);
        let binds: Vec<(&str, &str)> = value(BINDS).map_or("", |s| &s.value).split_whitespace().filter_map(|b| b.split_once('=')).collect();
        let mut holders: Vec<Holder> = SET
            .iter()
            .filter_map(|name| value(name))
            .map(|s| Holder { who: Who::Set(s.name.clone()), name: list().set(&s.name).into(), key: key(&s.value), usual: s.default.as_deref().and_then(key) })
            .collect();
        holders.extend(sounds.iter().map(|(id, key, name)| Holder { who: Who::Sound(*id), name: name.clone(), key: Some(key.clone()), usual: None }));
        // (One that xic was not told of is no key.)
        let ours = |key: &String| binds.contains(&(key.as_str(), SHELL));
        holders.extend(commands.iter().map(|c| Holder { who: Who::Own(c.id), name: c.name.clone(), key: c.key.clone().filter(ours), usual: None }));
        let changed = binds.iter().map(|&(key, does)| (key.to_string(), Some(does).filter(|d| ![NONE, SHELL].contains(d)).map(String::from))).collect();
        Self { changed, holders }
    }

    /// The user's changes as xic takes them.
    pub fn binds(&self) -> String {
        let own = |key: &str| self.holders.iter().any(|h| matches!(h.who, Who::Own(_)) && h.key.as_deref() == Some(key));
        let changed = self.changed.iter().map(|(key, does)| match does {
            None if own(key) => format!("{key}={SHELL}"),
            does => format!("{key}={}", does.as_deref().unwrap_or(NONE)),
        });
        let all: Vec<String> = changed.collect();
        if all.is_empty() { NONE.into() } else { all.join(" ") }
    }

    /// xic takes no more than that.
    pub fn fits(&self) -> bool {
        self.binds().len() <= MOST
    }

    fn change(&self, key: &str) -> Option<&Option<String>> {
        self.changed.iter().find(|(k, _)| k == key).map(|(_, does)| does)
    }

    /// What has this key.
    pub fn of(&self, key: &str) -> Option<Who> {
        let changed = self.change(key);
        if let Some(Some(does)) = changed {
            return Some(Who::Does(does.clone()));
        }
        let holder = self.holders.iter().find(|h| h.key.as_deref() == Some(key));
        let usual = || list().usual(key).filter(|_| changed.is_none());
        holder.map(|h| h.who.clone()).or_else(|| usual().map(|does| Who::Does(does.into())))
    }

    /// What it is, in words.
    pub fn name(&self, who: &Who) -> String {
        match who {
            Who::Does(does) => list().words(does).into(),
            who => self.holders.iter().find(|h| h.who == *who).map_or(String::new(), |h| h.name.clone()),
        }
    }

    /// Whether it can be on any key.
    pub fn moves(who: &Who) -> bool {
        !matches!(who, Who::Does(does) if !list().action(does).is_some_and(|a| a.given))
    }

    /// As if nobody had changed anything about this key.
    fn clear(&mut self, key: &str) {
        self.changed.retain(|(k, _)| k != key);
        self.holders.iter_mut().filter(|h| h.key.as_deref() == Some(key)).for_each(|h| h.key = None);
    }

    fn give(&mut self, key: &str, who: &Who) {
        self.clear(key);
        let usual = list().usual(key);
        match who {
            Who::Does(does) if usual == Some(does) => {}
            Who::Does(does) => self.changed.push((key.into(), Some(does.clone()))),
            who => {
                // (Those that xic tells us of are written with the changes.)
                if usual.is_some() || matches!(who, Who::Own(_)) {
                    self.changed.push((key.into(), None));
                }
                self.holders.iter_mut().filter(|h| h.who == *who).for_each(|h| h.key = Some(key.into()));
            }
        }
    }

    /// Whether another key does this in place of one of its own that no
    /// longer does. Not counted: `but`.
    fn elsewhere(&self, does: &str, but: &str) -> bool {
        let instead = self.changed.iter().filter(|(_, d)| d.as_deref() == Some(does)).count();
        let lost = |h: &&Home| h.does == does && h.key != but && self.of(&h.key) != Some(Who::Does(does.into()));
        instead > list().homes().filter(lost).count()
    }

    /// Nothing has this key any more: it does what it does as xic comes, if
    /// that has no other key instead.
    pub fn let_go(&mut self, key: &str) {
        self.clear(key);
        if list().usual(key).is_some_and(|does| self.elsewhere(does, key)) {
            self.changed.push((key.into(), None));
        }
    }

    /// This key does nothing.
    pub fn off(&mut self, key: &str) {
        self.clear(key);
        if list().usual(key).is_some() {
            self.changed.push((key.into(), None));
        }
    }

    /// What lost its key goes back to its usual one, where that is free.
    fn heal(&mut self, who: &Who) {
        let free = |keys: &Self, key: &str| keys.of(key).is_none();
        match who {
            Who::Does(does) => {
                let home = list().homes().find(|h| h.does == *does && self.change(&h.key) == Some(&None) && free(self, &h.key));
                if let Some(home) = home.filter(|h| !self.elsewhere(does, &h.key)) {
                    self.clear(&home.key);
                }
            }
            who => {
                let usual = self.holders.iter().find(|h| h.who == *who && h.key.is_none()).and_then(|h| h.usual.clone());
                if let Some(key) = usual.filter(|key| free(self, key)) {
                    self.give(&key, who);
                }
            }
        }
    }

    /// Those whose keys these moves take, each with its key.
    pub fn taken(&self, moves: &[Move]) -> Vec<(String, Who)> {
        let theirs = |key: &String| moves.iter().any(|m| m.from.as_ref() == Some(key));
        moves.iter().filter(|m| !theirs(&m.to)).filter_map(|m| Some((m.to.clone(), self.of(&m.to)?))).collect()
    }

    /// Does them. Those whose keys they take get those given up, with `swap`,
    /// or else none, if not their usual one.
    pub fn go(&mut self, moves: &[Move], swap: bool) {
        let taken = self.taken(moves);
        for from in moves.iter().filter_map(|m| m.from.as_ref()) {
            self.clear(from);
        }
        for m in moves {
            self.give(&m.to, &m.who);
        }
        for m in moves {
            let Some(from) = m.from.as_ref().filter(|from| moves.iter().all(|m| m.to != **from)) else { continue };
            match taken.iter().find(|(key, _)| *key == m.to).filter(|_| swap) {
                Some((_, other)) => self.give(from, other),
                None => self.let_go(from),
            }
        }
        for (_, other) in &taken {
            self.heal(other);
        }
    }

    /// Something of xic's has the key again that it comes with, and not `now`.
    pub fn back(&mut self, home: &str, now: Option<&str>) {
        let other = self.of(home);
        self.clear(home);
        if let Some(now) = now.filter(|now| *now != home) {
            self.let_go(now);
        }
        if let Some(other) = other {
            self.heal(&other);
        }
    }

    /// All that xic comes with is as it comes. What the user added stays, but
    /// on none of those keys.
    pub fn all_back(&mut self) {
        let moved: Vec<String> = self.places().into_iter().filter_map(|(home, now)| now.filter(|now| *now != home.key)).collect();
        for key in moved {
            self.clear(&key);
        }
        let theirs: Vec<String> = self.changed.iter().map(|(key, _)| key.clone()).filter(|key| list().usual(key).is_some()).collect();
        for key in theirs {
            self.clear(&key);
        }
        for who in SET.map(|name| Who::Set(name.into())) {
            let usual = self.holders.iter().find(|h| h.who == who).and_then(|h| h.usual.clone());
            if let Some(key) = usual {
                self.holders.iter_mut().filter(|h| h.who == who).for_each(|h| h.key = None);
                self.give(&key, &who);
            }
        }
    }

    /// Whether anything of xic's is on another key than it comes with.
    pub fn is_changed(&self) -> bool {
        let moved = self.holders.iter().any(|h| matches!(h.who, Who::Set(_)) && h.key != h.usual);
        moved || self.changed.iter().any(|(key, _)| list().usual(key).is_some())
    }

    /// Everything that a row shows, with the key that does it now: its own, or
    /// the first that the user has do it instead.
    pub fn places(&self) -> Vec<(&'static Home, Option<String>)> {
        let mut instead: Vec<&(String, Option<String>)> = self.changed.iter().filter(|(_, does)| does.is_some()).collect();
        let shown = list().shown();
        let place = |home: &'static Home| {
            if self.of(&home.key) == Some(Who::Does(home.does.clone())) {
                return (home, Some(home.key.clone()));
            }
            let at = instead.iter().position(|(_, does)| does.as_ref() == Some(&home.does));
            (home, at.map(|at| instead.remove(at).0.clone()))
        };
        shown.map(place).collect()
    }

    /// The keys that the user has do something of xic's besides its own.
    pub fn added(&self) -> Vec<(String, String)> {
        let placed: Vec<String> = self.places().into_iter().filter_map(|(_, now)| now).collect();
        let more = self.changed.iter().filter(|(key, _)| !placed.contains(key));
        more.filter_map(|(key, does)| Some((key.clone(), does.clone()?))).collect()
    }
}

#[cfg(test)]
mod tests;
