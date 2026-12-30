//! What a press on the page does, and the keys that xic tells for it. xic says
//! the next key instead of doing it (`Backend::catch_key`), as no other way
//! would a key come here that does something already.

use super::keys::{Holder, Keys, Move, Who, BINDS};
use super::lines::{all_ten, lines, Id, Line, Slot};
use super::list::said;
use super::*;
use crate::launcher::desktop;
use crate::services::commands::{Command, Run};
use crate::services::compositor::Caught;

/// Several things in words: `“Louder”`, `“Go to workspace 1–10”`.
fn named(names: &[String]) -> String {
    let parted = |name: &String| name.rsplit_once(' ').filter(|(_, n)| n.parse::<u32>().is_ok()).map(|(of, n)| (of.to_string(), n.to_string()));
    let numbered: Option<Vec<(String, String)>> = names.iter().map(parted).collect();
    if let Some([first, .., last]) = numbered.as_deref().filter(|all| all.iter().all(|n| n.0 == all[0].0)) {
        return format!("\u{201c}{} {}\u{2013}{}\u{201d}", first.0, first.1, last.1);
    }
    match names {
        [] => String::new(),
        [one] => format!("\u{201c}{one}\u{201d}"),
        [one, more @ ..] => format!("\u{201c}{one}\u{201d} and {} more", more.len()),
    }
}

/// What had a key before and has none now, but for what the user meant to.
fn lost(before: &Keys, after: &Keys, meant: &[Who]) -> Vec<String> {
    let does = |keys: &Keys| -> Vec<Who> {
        let placed = keys.places().into_iter().filter(|(_, now)| now.is_some()).map(|(home, _)| Who::Does(home.does.clone()));
        let holders = keys.holders.iter().filter(|h| h.key.is_some()).map(|h| h.who.clone());
        placed.chain(keys.added().into_iter().map(|(_, does)| Who::Does(does))).chain(holders).collect()
    };
    let now = does(after);
    let mut gone: Vec<Who> = Vec::new();
    for who in does(before) {
        if !now.contains(&who) && !meant.contains(&who) && !gone.contains(&who) {
            gone.push(who);
        }
    }
    gone.iter().map(|who| before.name(who)).collect()
}

/// What a line's keys, or that which is to have one, are changed by.
struct Change {
    line: Option<Line>,
    slots: Vec<Slot>,
}

impl AppState {
    /// Who has which key; none where that cannot be changed.
    fn shortcut_keys(&self) -> Option<Keys> {
        let told = self.backend.as_ref()?.settings();
        let able = told.iter().any(|s| s.name == BINDS);
        able.then(|| Keys::new(told, &self.xsboard.keyed(), &self.commands.all))
    }

    fn shortcut_lines(&self, keys: &Keys) -> Vec<Line> {
        let told = self.backend.as_ref().map_or(&[][..], |b| b.settings());
        let all = lines(keys, told, self.settings_shortcuts.line());
        all.into_iter().flat_map(|(_, lines)| lines).filter(|l| !l.slots.is_empty()).collect()
    }

    #[cfg(test)]
    pub(super) fn shortcut_changes(&self) -> Vec<Line> {
        self.shortcut_keys().map_or(Vec::new(), |keys| self.shortcut_lines(&keys))
    }

    fn shortcut_change(&self, keys: &Keys, about: &About) -> Option<Change> {
        match about {
            About::New(new) => {
                let who = match new {
                    New::Does(does) => Who::Does(does.clone()),
                    _ => Who::Own(self.commands.free()),
                };
                Some(Change { line: None, slots: vec![Slot { who, says: new.name(), home: None, key: None }] })
            }
            About::Line(id, k) => {
                let line = self.shortcut_lines(keys).into_iter().find(|l| l.id == *id)?;
                let slots = if line.is_ten() { line.slots.clone() } else { vec![line.slots.get(*k)?.clone()] };
                Some(Change { line: Some(line), slots })
            }
        }
    }

    /// Nothing is being changed or added any more; whether anything was.
    pub(in crate::app::settings) fn shortcuts_rest(&mut self) -> bool {
        let st = &mut self.settings_shortcuts;
        let waits = matches!(&st.open, Some(Open { step: Step::Waits(_), .. }));
        let was = st.open.take().is_some() | st.form.take().is_some() | std::mem::take(&mut st.sure);
        if waits {
            self.backend.iter().for_each(|b| b.catch_key(false));
        }
        was
    }

    /// The next key is for this. `says`: what was wrong with the last.
    fn ask_key(&mut self, about: About, says: Vec<String>) {
        let change = self.shortcut_keys().and_then(|keys| self.shortcut_change(&keys, &about));
        let Some(change) = change else {
            self.shortcuts_rest();
            return;
        };
        let moves = change.slots.iter().all(|s| Keys::moves(&s.who));
        let waited = matches!(&self.settings_shortcuts.open, Some(Open { step: Step::Waits(_), .. }));
        if moves || waited {
            self.backend.iter().for_each(|b| b.catch_key(moves));
        }
        let step = match moves {
            true if change.slots.len() > 1 && says.is_empty() => Step::Waits(vec!["With any digit: all ten change.".into()]),
            true => Step::Waits(says),
            false => Step::Rests(vec!["No other key can do that.".into()]),
        };
        self.settings_shortcuts.sure = false;
        self.settings_shortcuts.open = Some(Open { about, step });
        self.shortcut_seen();
    }

    /// Scrolls to where what is open is seen whole.
    fn shortcut_seen(&mut self) {
        let (Some(i), Some(fonts)) = (self.settings, self.fonts.as_ref()) else { return };
        let v = self.settings_view(i);
        let room = shell::viewport(&v).h;
        if let Some((top, end)) = shell::page(&v, PAGE_SHORTCUTS, None, (fonts, &SetAnim::default()), 0).open {
            self.settings_scroll = self.settings_scroll.max(end.saturating_sub(room)).min(top);
        }
    }

    /// xic says which key was pressed, or that none was.
    pub(crate) fn key_caught(&mut self, key: &str, does: &str, outcome: Caught) {
        let Some(Open { about, step: Step::Waits(_) }) = self.settings_shortcuts.open.clone() else { return };
        self.dirty_settings();
        let again = |app: &mut Self, says: Vec<String>| app.ask_key(about.clone(), says);
        match outcome {
            Caught::GivenUp => {
                // (It waits no more, and needs not be told.)
                self.settings_shortcuts.open = None;
                self.settings_shortcuts.form = None;
            }
            Caught::Types => again(self, vec![format!("{} alone is for typing: hold Super, Ctrl or Alt too.", said(key))]),
            Caught::Nameless => again(self, vec!["That key has no name: take another one.".into()]),
            Caught::Fits => {
                let found = self.shortcut_keys().and_then(|keys| Some((self.shortcut_change(&keys, &about)?, keys)));
                let Some((change, keys)) = found else { return self.settings_shortcuts.open = None };
                let to = if change.slots.len() > 1 { all_ten(key) } else { Some(vec![key.to_string()]) };
                let Some(to) = to else { return again(self, vec!["Press them with one of the digits.".into()]) };
                let moves = change.slots.iter().zip(to).map(|(slot, to)| Move { who: slot.who.clone(), from: slot.key.clone(), to });
                let moves: Vec<Move> = moves.filter(|m| m.from.as_ref() != Some(&m.to)).collect();
                let mut taken = keys.taken(&moves);
                // (A key of an xic that has more of them than we know.)
                if taken.is_empty() && moves.len() == 1 && list::list().usual(key).is_none() && list::list().action(does).is_some() {
                    taken.push((key.into(), Who::Does(does.into())));
                }
                if moves.is_empty() || taken.is_empty() {
                    return self.give_keys_to(about, &moves, false);
                }
                if taken.iter().all(|(key, who)| moves.iter().any(|m| m.to == *key && m.who == *who)) {
                    return again(self, vec![format!("{} does that already.", said(key))]);
                }
                let names: Vec<String> = taken.iter().map(|(_, who)| keys.name(who)).collect();
                let pressed = if change.slots.len() > 1 { with_digits(key) } else { said(key) };
                let swap = moves.iter().all(|m| m.from.is_some()) && taken.iter().all(|(_, who)| Keys::moves(who));
                let says = vec![format!("{pressed} is {}.", named(&names)), "Use it anyway?".into()];
                self.settings_shortcuts.open = Some(Open { about, step: Step::Asks { moves, swap, says } });
                self.shortcut_seen();
            }
        }
    }

    /// Does the moves, and goes on to the row's next key, if it has one.
    fn give_keys_to(&mut self, about: About, moves: &[Move], swap: bool) {
        let Some(before) = self.shortcut_keys() else { return };
        let mut keys = before.clone();
        let mut new = None;
        if let (About::New(what @ (New::App { .. } | New::Line(_))), Some(Move { who: Who::Own(id), to, .. })) = (&about, moves.first()) {
            keys.holders.push(Holder { who: Who::Own(*id), name: what.name(), key: None, usual: None });
            let run = match what {
                New::App { id, .. } => Run::App(id.clone()),
                _ => Run::Line(what.name()),
            };
            new = Some(Command { id: *id, name: what.name(), run, key: Some(to.clone()) });
        }
        keys.go(moves, swap);
        self.keep_keys(&before, &keys, new, &[]);
        let next = match about {
            About::Line(id, 0) => {
                let two = self.shortcut_lines(&before).iter().any(|l| l.id == id && l.slots.len() == 2);
                two.then_some(About::Line(id, 1))
            }
            _ => None,
        };
        match next {
            Some(next) => self.ask_key(next, Vec::new()),
            None => {
                self.settings_shortcuts.open = None;
                self.settings_shortcuts.form = None;
            }
        }
    }

    /// Has xic, the soundboard and the user's commands have the keys so, and
    /// says what has none any more that was not `meant` to.
    fn keep_keys(&mut self, before: &Keys, keys: &Keys, new: Option<Command>, meant: &[Who]) {
        self.settings_shortcuts.note.clear();
        if !keys.fits() {
            self.settings_shortcuts.note = "xic takes no more changes than there are".into();
            return;
        }
        // The binds first: what one gave up is free for the others then.
        if let Some(b) = self.backend.as_mut().filter(|_| before.binds() != keys.binds()) {
            b.keep_setting(BINDS, &keys.binds());
        }
        let key_of = |keys: &Keys, who: &Who| keys.holders.iter().find(|h| h.who == *who).map(|h| h.key.clone());
        let changed: Vec<(Who, Option<String>)> = keys.holders.iter().filter(|h| key_of(before, &h.who) != Some(h.key.clone())).map(|h| (h.who.clone(), h.key.clone())).collect();
        for (who, key) in &changed {
            if let (Who::Set(name), Some(b)) = (who, self.backend.as_mut()) {
                b.keep_setting(name, key.as_deref().unwrap_or("none"));
            }
        }
        let commands = &mut self.commands;
        let had = commands.all.len();
        commands.all.retain(|c| key_of(keys, &Who::Own(c.id)).is_some());
        let mut touched = had != commands.all.len() || new.is_some();
        commands.all.extend(new);
        for (who, key) in &changed {
            if let Some(command) = commands.all.iter_mut().find(|c| *who == Who::Own(c.id)) {
                (command.key, touched) = (key.clone(), true);
            }
        }
        if touched {
            commands.save();
        }
        let sounds: Vec<(Option<u32>, Option<String>)> = changed.into_iter().filter_map(|(who, key)| if let Who::Sound(id) = who { Some((id, key)) } else { None }).collect();
        if !sounds.is_empty() {
            self.xsboard_take(&sounds);
        }
        let lost = lost(before, keys, meant);
        if !lost.is_empty() {
            self.settings_shortcuts.note = format!("{} {} no key now", named(&lost), if lost.len() == 1 { "has" } else { "have" });
        }
    }

    /// What the open line has a button for.
    fn shortcut_do(&mut self, what: Do) {
        let Some(keys) = self.shortcut_keys() else { return };
        let open = self.settings_shortcuts.open.clone();
        let mut after = keys.clone();
        match (what, open) {
            (Do::Add, _) => {
                let was = self.settings_shortcuts.form.is_some();
                self.shortcuts_rest();
                self.settings_shortcuts.note.clear();
                if !was {
                    self.settings_shortcuts.form = Some(Form::new(desktop::scan()));
                    self.settings_scroll = 0;
                }
            }
            (Do::AllBack, _) if self.settings_shortcuts.sure => {
                self.shortcuts_rest();
                after.all_back();
                self.keep_keys(&keys, &after, None, &[]);
            }
            (Do::AllBack, _) => {
                self.shortcuts_rest();
                self.settings_shortcuts.sure = true;
            }
            (Do::Swap | Do::Take, Some(Open { about, step: Step::Asks { moves, .. } })) => self.give_keys_to(about, &moves, what == Do::Swap),
            (Do::Off, Some(Open { about, .. })) => {
                let Some(change) = self.shortcut_change(&keys, &about) else { return };
                for slot in &change.slots {
                    let listed = matches!(&change.line, Some(Line { id: Id::Row(..), .. }));
                    match &slot.key {
                        Some(key) if listed => after.off(key),
                        Some(key) => after.let_go(key),
                        None => {}
                    }
                    if matches!(slot.who, Who::Own(_)) {
                        after.holders.retain(|h| h.who != slot.who);
                    }
                }
                let meant: Vec<Who> = change.slots.iter().map(|s| s.who.clone()).collect();
                self.shortcuts_rest();
                self.keep_keys(&keys, &after, None, &meant);
            }
            (Do::Back, Some(Open { about, .. })) => {
                let Some(line) = self.shortcut_change(&keys, &about).and_then(|c| c.line) else { return };
                for slot in &line.slots {
                    match (&slot.who, &slot.home) {
                        (Who::Does(_), Some(home)) => after.back(home, slot.key.as_deref()),
                        (who, Some(home)) if slot.key.as_ref() != Some(home) => after.go(&[Move { who: who.clone(), from: slot.key.clone(), to: home.clone() }], false),
                        _ => {}
                    }
                }
                self.shortcuts_rest();
                self.keep_keys(&keys, &after, None, &[]);
            }
            (Do::Stay, _) => {
                self.shortcuts_rest();
            }
            _ => {}
        }
    }

    /// A key that xic has for us was pressed, wherever the user is.
    pub(crate) fn shell_key(&mut self, key: &str) {
        let command = self.commands.on(key).filter(|_| !self.xsboard.is_keying()).map(|c| (c.name.clone(), c.run.clone()));
        let Some((name, run)) = command else { return self.xsboard_pressed(key) };
        let id = match run {
            Run::Line(line) => return self.spawn_detached(&["sh".into(), "-c".into(), line]),
            Run::App(id) => id,
        };
        let apps = desktop::scan();
        let terminal = desktop::terminal(&apps);
        match apps.into_iter().find(|a| a.id == id) {
            Some(app) => self.spawn_detached(&app.started_in(&terminal)),
            None => self.spawn_detached(&["notify-send".into(), "-a".into(), "Shortcuts".into(), "--".into(), format!("{name} is not installed any more"), format!("{} was to start it", said(key))]),
        }
    }
}

/// `Super+Shift+1–0`, of any one of them.
fn with_digits(key: &str) -> String {
    let held = list::parted(key).0;
    format!("{}1\u{2013}0", if held.is_empty() { String::new() } else { format!("{}+", said(held)) })
}

pub(super) fn press(app: &mut AppState, act: Act, _: usize, _: &str) -> bool {
    match act {
        Act::KeyLine(k) => {
            let line = app.shortcut_keys().and_then(|keys| app.shortcut_lines(&keys).into_iter().nth(k as usize));
            let Some(line) = line else { return false };
            let same = app.settings_shortcuts.line() == Some(&line.id);
            app.settings_shortcuts.note.clear();
            app.settings_shortcuts.form = None;
            if same {
                app.shortcuts_rest();
            } else {
                app.ask_key(About::Line(line.id, 0), Vec::new());
            }
        }
        Act::KeySlot(k) => {
            let Some(id) = app.settings_shortcuts.line().cloned() else { return false };
            app.ask_key(About::Line(id, k as usize), Vec::new());
        }
        Act::KeyPick(k) => {
            let new = app.settings_shortcuts.form.as_ref().and_then(|f| f.found().into_iter().nth(k as usize));
            let Some(new) = new else { return false };
            app.ask_key(About::New(new), Vec::new());
        }
        Act::KeyDo(what) => match Do::ALL.get(what as usize) {
            Some(what) => app.shortcut_do(*what),
            None => return false,
        },
        _ => return false,
    }
    true
}

/// Typing what a new one is for.
pub(super) fn key(app: &mut AppState, k: crate::launcher::Key) -> bool {
    use crate::launcher::Key;
    let st = &mut app.settings_shortcuts;
    let Some(form) = st.form.as_mut().filter(|_| st.open.is_none()) else { return false };
    match k {
        Key::Text(t) => form.typed.push_str(&t),
        Key::Backspace => drop(form.typed.pop()),
        Key::BackWord => form.typed.truncate(form.typed.trim_end().rfind(' ').map_or(0, |at| at + 1)),
        Key::BackAll => form.typed.clear(),
        Key::Enter | Key::Tab => return press(app, Act::KeyPick(0), 0, ""),
        _ => return false,
    }
    true
}
