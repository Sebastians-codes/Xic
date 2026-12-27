//! The page of the keyboard on xic: the languages it goes through, and what
//! Caps Lock is. Both are settings of xic, which makes the keymap. What
//! languages there are and what a person calls them is in the list that comes
//! with xkeyboard-config, read as the panel opens.

use super::*;
use crate::launcher::Key;
use std::rc::Rc;

pub(super) const PAGE: PageMod = PageMod { layout, press, key, drag: super::no_drag, capture: super::no_capture };

/// xic's setting: layouts as xkb names them, `us,se(dvorak)`, the first the one
/// it starts with.
const LAYOUTS: &str = "keyboard-layouts";
/// So many it takes.
const MOST: usize = 4;
/// So many of those found are listed: typing finds the others.
const LISTED: usize = 8;
/// Where that list is, new and old.
const LISTS: [&str; 2] = ["/usr/share/xkeyboard-config-2/rules/evdev.lst", "/usr/share/X11/xkb/rules/evdev.lst"];

#[derive(Clone, Debug, PartialEq)]
struct Language {
    /// xkb's name for it, and a person's.
    code: String,
    name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// xic is a window on another desktop, whose keymap its programs have.
    nested: bool,
    /// The plain ones first, then their variants.
    all: Rc<[Language]>,
    /// Looking for another one: what is typed.
    typed: Option<String>,
}

/// The languages in xkeyboard-config's list, which has a line for each under
/// `! layout` and `! variant`, and other things under other headings.
fn read(list: &str) -> Vec<Language> {
    let (mut under, mut all) = ("", Vec::new());
    for line in list.lines() {
        if let Some(heading) = line.strip_prefix('!') {
            under = heading.trim();
            continue;
        }
        let Some((code, name)) = line.trim().split_once(char::is_whitespace) else { continue };
        let name = name.trim_start();
        match (under, name.split_once(": ")) {
            // (A place for one's own, which nobody has made.)
            ("layout", _) if code == "custom" => {}
            ("layout", _) => all.push(Language { code: code.into(), name: name.into() }),
            ("variant", Some((layout, name))) => all.push(Language { code: format!("{layout}({code})"), name: name.into() }),
            _ => {}
        }
    }
    all
}

impl Language {
    /// How well it answers to those words: less is better, none not at all.
    fn answers(&self, words: &[String]) -> Option<u32> {
        let name = self.name.to_lowercase();
        let of = |w: &String| match () {
            _ if self.code == *w => Some(0),
            _ if name.starts_with(w.as_str()) => Some(1),
            _ if name.split(|c: char| !c.is_alphanumeric()).any(|n| n.starts_with(w.as_str())) => Some(2),
            _ if name.contains(w.as_str()) || self.code.contains(w.as_str()) => Some(3),
            _ => None,
        };
        words.iter().map(of).sum()
    }
}

impl State {
    /// What a person calls the one with that code.
    fn name<'a>(&'a self, code: &'a str) -> &'a str {
        self.all.iter().find(|l| l.code == code).map_or(code, |l| &l.name)
    }

    /// Those that answer to what is typed and are not `chosen`, best first.
    fn found(&self, chosen: &[&str]) -> Vec<&Language> {
        let Some(typed) = &self.typed else { return Vec::new() };
        let words: Vec<String> = typed.to_lowercase().split_whitespace().map(String::from).collect();
        let others = self.all.iter().filter(|l| !chosen.contains(&l.code.as_str()));
        let mut found: Vec<(u32, &Language)> = others.filter_map(|l| Some((l.answers(&words)?, l))).collect();
        found.sort_by_key(|(how, _)| *how);
        found.into_iter().map(|(_, l)| l).collect()
    }
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let told = v.xic.as_deref().unwrap_or(&[]);
    let Some(now) = told.iter().find(|s| s.name == LAYOUTS) else {
        c.label(c.y, "Nothing to choose yet", "the xic that runs is an older one: sign out and in again");
        c.y += ROW_I;
        return;
    };
    let st = &v.keyboard;
    if st.nested {
        c.label(c.y, "This changes nothing here", "xic runs in a window, and the desktop around it says what the keys are");
        c.y += ROW_I;
    }
    let chosen: Vec<&str> = now.value.split(',').collect();
    c.group("Languages");
    for (k, code) in chosen.iter().enumerate() {
        let (y, w) = (c.y, 84);
        c.label(y, st.name(code), if k == 0 { "it starts with this one" } else { "" });
        if chosen.len() > 1 {
            c.button(c.x1 - w, c.mid(y), w, SEG_H, "Remove", Act::LanguageRemove(k as u8));
        }
        if k > 0 {
            c.button(c.x1 - 2 * w - 8, c.mid(y), w, SEG_H, "Up", Act::LanguageUp(k as u8));
        }
        c.y += ROW_I;
    }
    if chosen.len() < MOST {
        c.push("Add a language", "Mod+Space goes from one to the next", (if st.typed.is_some() { "Cancel" } else { "Add\u{2026}" }, 110), Act::LanguageAdd);
        looking(c, st, &chosen);
    } else {
        c.label(c.y, "Add a language", "four are the most there can be: remove one first");
        c.y += ROW_I;
    }
    c.also("keyboard layout languages input switch dvorak colemak keymap");
    xic::rows(c, told, v);
}

/// The field and what answers to it.
fn looking(c: &mut Ctx, st: &State, chosen: &[&str]) {
    let Some(typed) = &st.typed else { return };
    c.field(c.x0, c.mid(c.y), c.x1 - c.x0, typed, "A language or a layout: Swedish, Dvorak\u{2026}", true, Act::LanguageField);
    c.y += ROW_I;
    let found = st.found(chosen);
    for (k, l) in found.iter().take(LISTED).enumerate() {
        // (Enter takes the first.)
        c.entry(&l.name, &l.code, k == 0 && !typed.is_empty(), Act::LanguageTake(k as u8));
    }
    let more = found.len().saturating_sub(LISTED);
    if found.is_empty() {
        c.line("None is called that", N::dim(), "");
    } else if more > 0 {
        c.line(&format!("and {more} more: type more of its name"), N::dim(), "");
    }
}

/// The panel opens: what languages there are.
pub(super) fn opened(app: &mut AppState) {
    if app.backend.as_ref().is_some_and(|b| b.name() == "xic") {
        let list = LISTS.iter().find_map(|path| std::fs::read_to_string(path).ok()).unwrap_or_default();
        app.settings_keyboard = State { nested: crate::app::idle::nested(), all: read(&list).into(), typed: None };
    }
}

fn press(app: &mut AppState, act: Act, i: usize, name: &str) -> bool {
    let Some(backend) = app.backend.as_mut() else { return false };
    let Some(now) = backend.settings().iter().find(|s| s.name == LAYOUTS).map(|s| s.value.clone()) else { return false };
    let mut chosen: Vec<&str> = now.split(',').collect();
    let room = chosen.len() < MOST;
    let st = &mut app.settings_keyboard;
    let taken;
    match act {
        Act::LanguageAdd => {
            st.typed = if st.typed.is_none() && room { Some(String::new()) } else { None };
            return true;
        }
        Act::LanguageTake(k) if room => {
            let Some(code) = st.found(&chosen).get(k as usize).map(|l| l.code.clone()) else { return false };
            (taken, st.typed) = (code, None);
            chosen.push(&taken);
        }
        Act::LanguageUp(k) if k > 0 && (k as usize) < chosen.len() => chosen.swap(k as usize - 1, k as usize),
        Act::LanguageRemove(k) if chosen.len() > 1 && (k as usize) < chosen.len() => drop(chosen.remove(k as usize)),
        act => return xic::press(app, act, i, name),
    }
    backend.keep_setting(LAYOUTS, &chosen.join(","));
    true
}

fn key(app: &mut AppState, k: Key) -> bool {
    let Some(typed) = &mut app.settings_keyboard.typed else { return false };
    match k {
        Key::Text(t) => typed.push_str(&t),
        Key::Backspace => drop(typed.pop()),
        Key::BackWord => typed.truncate(typed.trim_end().rfind(' ').map_or(0, |at| at + 1)),
        Key::BackAll => typed.clear(),
        Key::Enter | Key::Tab => return press(app, Act::LanguageTake(0), 0, ""),
        _ => return false,
    }
    true
}

#[cfg(test)]
pub(super) mod tests;
