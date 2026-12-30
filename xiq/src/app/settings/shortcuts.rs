//! Every shortcut there is on xic, on a page of its own: opened by `?`, by the
//! button beside the cross or from the sidebar, and found by what one does or by
//! its keys. Pressing one has the next keys pressed do it. What xic's keys do as
//! it comes is xic's list ([`list`]); who has which key is reckoned in [`keys`],
//! the lines to show are made in [`lines`], and [`change`] is what is done.
//! xic is told only what is different (`binds`), and never what a command of the
//! user's is.

use super::*;
use crate::launcher::desktop::App;
use keys::{Keys, BINDS};
use lines::{lines, Cap, Id, Line};
use std::rc::Rc;

mod change;
mod keys;
mod lines;
mod list;
#[cfg(test)]
pub(super) mod tests;

pub use keys::Sound;

pub(super) const PAGE: PageMod = PageMod { layout, press: change::press, key: change::key, drag: super::no_drag, capture: super::no_capture };

/// What holds for many of them.
const NOTES: [&str; 2] = ["The arrows do as H J K L do, but where windows float: there Super and an arrow place the window.", "Past the last window down or up, J and K go on to the next workspace."];
const NOTE_H: u32 = 20;
/// The line above them, with the buttons for all of them.
const TOP_H: u32 = 40;
/// A line, a card's heading, and what is between two cards.
const LINE: u32 = 28;
const HEAD: u32 = 30;
const APART: u32 = 16;
const INSIDE: u32 = 14;
const CAP_H: u32 = 20;
/// Something said under a line, and the buttons there.
const SAID: u32 = 18;
const BUTTONS: u32 = 40;
/// So many of those found are listed: typing finds the others.
const LISTED: usize = 8;
const WAITS: &str = "Press the new keys\u{2026}";

/// What there is a button for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    /// No key does it any more.
    Off,
    /// It has the key again that it comes with.
    Back,
    /// What has the key gets this one's.
    Swap,
    Take,
    /// Nothing is changed.
    Stay,
    Add,
    /// The field for what a new one is for.
    Field,
    AllBack,
}

impl Do {
    const ALL: [Do; 8] = [Do::Off, Do::Back, Do::Swap, Do::Take, Do::Stay, Do::Add, Do::Field, Do::AllBack];

    fn act(self) -> Act {
        Act::KeyDo(self as u8)
    }
}

/// What a new shortcut is for.
#[derive(Clone, Debug, PartialEq)]
enum New {
    App { id: String, name: String },
    /// A line for the shell.
    Line(String),
    /// Something xic does, by its name.
    Does(String),
}

impl New {
    fn name(&self) -> String {
        match self {
            New::App { name, .. } => name.clone(),
            New::Line(line) => line.clone(),
            New::Does(does) => list::list().words(does).into(),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            New::App { .. } => "app",
            New::Line(_) => "command",
            New::Does(_) => "",
        }
    }
}

/// Which keys are changed: the `k`th of a line, or those of a new one.
#[derive(Clone, Debug, PartialEq)]
enum About {
    Line(Id, usize),
    New(New),
}

/// How far that is, each with what is said of it.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    /// The next key is it.
    Waits(Vec<String>),
    /// The key is something else's.
    Asks { moves: Vec<keys::Move>, swap: bool, says: Vec<String> },
    /// There is nothing to press.
    Rests(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
struct Open {
    about: About,
    step: Step,
}

/// Looking for what a new one is for.
#[derive(Clone, Debug, PartialEq)]
struct Form {
    typed: String,
    apps: Rc<[App]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    open: Option<Open>,
    form: Option<Form>,
    /// What came of the last change.
    note: String,
    /// All are put back once that is pressed again.
    sure: bool,
}

impl State {
    fn line(&self) -> Option<&Id> {
        match &self.open.as_ref()?.about {
            About::Line(id, _) => Some(id),
            About::New(_) => None,
        }
    }
}

impl Form {
    fn new(apps: Vec<App>) -> Self {
        Self { typed: String::new(), apps: apps.into() }
    }

    /// What answers to what is typed, the best first, and last the line itself
    /// as a command.
    fn found(&self) -> Vec<New> {
        let words: Vec<String> = self.typed.to_lowercase().split_whitespace().map(String::from).collect();
        if words.is_empty() {
            return Vec::new();
        }
        // Less is better, none not at all.
        let answers = |name: &str, also: &str| -> Option<u32> {
            let (name, also) = (name.to_lowercase(), also.to_lowercase());
            let of = |w: &String| match () {
                _ if name.starts_with(w.as_str()) => Some(0),
                _ if name.split(|c: char| !c.is_alphanumeric()).any(|n| n.starts_with(w.as_str())) => Some(1),
                _ if name.contains(w.as_str()) => Some(2),
                _ if also.contains(w.as_str()) => Some(3),
                _ => None,
            };
            words.iter().map(of).sum()
        };
        let apps = self.apps.iter().filter_map(|a| Some((answers(&a.name, &format!("{} {} {}", a.exec_name, a.generic, a.keywords))?, New::App { id: a.id.clone(), name: a.name.clone() })));
        let does = list::list().actions.iter().filter(|a| a.given).filter_map(|a| Some((answers(&a.words, &a.name)?, New::Does(a.name.clone()))));
        let mut found: Vec<(u32, New)> = apps.chain(does).collect();
        found.sort_by_key(|(how, _)| *how);
        let line = New::Line(self.typed.trim().into());
        found.into_iter().map(|(_, new)| new).take(LISTED).chain([line]).collect()
    }
}

/// Something in a card, from its top on.
enum Bit<'a> {
    /// A line, which one of those that can be changed, and whether its keys
    /// are waited for.
    Line(&'a Line, Option<u8>, bool),
    /// One of the open line's keys.
    Slot(&'a lines::Slot, u8, bool),
    Said(&'a str),
    Buttons(Vec<(&'static str, Do)>),
}

impl Bit<'_> {
    fn height(&self) -> u32 {
        match self {
            Bit::Line(..) | Bit::Slot(..) => LINE,
            Bit::Said(_) => SAID,
            Bit::Buttons(_) => BUTTONS,
        }
    }
}

struct Group<'a> {
    name: &'a str,
    bits: Vec<Bit<'a>>,
}

impl Group<'_> {
    fn inside(&self) -> u32 {
        self.bits.iter().map(Bit::height).sum::<u32>() + 2 * CARD_PAD as u32
    }

    fn height(&self) -> u32 {
        HEAD + self.inside() + APART
    }
}

/// What is said under what is open, and the buttons there. `off`: what the
/// one is called that has it have no key; `changed`: it can be put back.
fn below<'a>(step: &'a Step, off: Option<&'static str>, changed: bool) -> Vec<Bit<'a>> {
    let (says, buttons) = match step {
        Step::Asks { says, swap, .. } => (says, [swap.then_some(("Swap them", Do::Swap)), Some(("Use it", Do::Take)), Some(("Cancel", Do::Stay))]),
        Step::Waits(says) | Step::Rests(says) => (says, [off.map(|off| (off, Do::Off)), changed.then_some(("Reset", Do::Back)), Some(("Cancel", Do::Stay))]),
    };
    says.iter().map(|s| Bit::Said(s)).chain([Bit::Buttons(buttons.into_iter().flatten().collect())]).collect()
}

/// The cards, with what is open in them.
fn groups<'a>(all: &'a [(String, Vec<Line>)], st: &'a State, able: bool) -> Vec<Group<'a>> {
    let mut count = 0..=u8::MAX;
    let group = |(name, lines): &'a (String, Vec<Line>)| {
        let mut bits = Vec::new();
        for line in lines {
            let at = if able && !line.slots.is_empty() { count.next() } else { None };
            let open = st.open.as_ref().and_then(|open| match &open.about {
                About::Line(id, k) if *id == line.id => Some((*k, &open.step)),
                _ => None,
            });
            let Some((k, step)) = open else {
                bits.push(Bit::Line(line, at, false));
                continue;
            };
            let waits = matches!(step, Step::Waits(_));
            let two = line.slots.len() == 2;
            bits.push(Bit::Line(line, at, waits && !two));
            if two {
                bits.extend(line.slots.iter().enumerate().map(|(n, slot)| Bit::Slot(slot, n as u8, waits && n == k)));
            }
            let has = if line.is_ten() { line.slots.iter().any(|s| s.key.is_some()) } else { line.slots.get(k).is_some_and(|s| s.key.is_some()) };
            let own = matches!(line.id, Id::Added(_) | Id::Has(keys::Who::Own(_)));
            let off = if own { Some("Remove") } else { has.then_some("Turn off") };
            bits.extend(below(step, off, line.changed()));
        }
        Group { name, bits }
    };
    all.iter().map(group).collect()
}

/// How many of the groups are in the left of the two columns, by how many
/// lines each has: as is lowest.
fn split(lines: &[usize]) -> usize {
    let high = |of: &[usize]| of.iter().map(|n| HEAD + *n as u32 * LINE + 2 * CARD_PAD as u32 + APART).sum::<u32>();
    (0..=lines.len()).min_by_key(|&k| high(&lines[..k]).max(high(&lines[k..]))).unwrap_or(0)
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let told = v.xic.as_deref().unwrap_or(&[]);
    let able = told.iter().any(|s| s.name == BINDS);
    let keys = Keys::new(told, &v.sounds, &v.commands);
    let st = &v.shortcuts;
    let mut top = c.y - CARD_PAD;
    head(c, st, able.then(|| keys.is_changed()), top);
    top += TOP_H as i32;
    for note in NOTES {
        if let Some(r) = c.vr(c.x0, top, c.x1 - c.x0, NOTE_H) {
            c.text(r, note, N::dim(), 12.0, 0.0, HAlign::Left);
        }
        top += NOTE_H as i32;
    }
    c.drawn_to(top + 8);
    if let Some(form) = &st.form {
        new_one(c, form, st.open.as_ref());
        c.close();
        c.drawn_to(c.y + APART as i32);
    }
    let all = lines(&keys, told, st.line());
    let groups = groups(&all, st, able);
    // (As with nothing open: no card is to change sides under the pointer.)
    let still: Vec<usize> = lines(&keys, told, None).iter().map(|(_, lines)| lines.len()).collect();
    let (left, right) = groups.split_at(split(&still));
    let w = (X1 - X0 + 2 * CARD_X - APART) / 2;
    let (top, mut end) = (c.y, c.y);
    for (x, groups) in [(X0 - CARD_X, left), (X0 - CARD_X + w + APART, right)] {
        let mut y = top;
        for group in groups {
            card(c, group, (x, y), w);
            y += group.height() as i32;
        }
        end = end.max(y - APART as i32);
    }
    c.drawn_to(end);
}

/// What came of the last change or what there is to do, and the buttons for all
/// of them; `changed`: some are not as they come, none: they cannot be changed.
fn head(c: &mut Ctx, st: &State, changed: Option<bool>, y: i32) {
    let mut end = c.x1 + CARD_X;
    let says = match changed {
        None => "To change them, sign out and in again: the xic that runs is an older one",
        _ if !st.note.is_empty() => &st.note,
        _ => "Press one to change its keys",
    };
    let add = if st.form.is_some() { "Cancel" } else { "Add a shortcut" };
    let all = [("Reset all", Do::AllBack, changed == Some(true) && !st.sure), ("Reset all, really", Do::AllBack, changed == Some(true) && st.sure), (add, Do::Add, changed.is_some())];
    for (label, what, _) in all.into_iter().rev().filter(|b| b.2) {
        let w = c.fonts.measure(Family::Sans, label, 13.0, 0.0) + 28;
        end -= w;
        c.button(end, y, w, SEG_H, label, what.act());
        end -= 8;
    }
    if changed.is_some() {
        c.name(y, "", "Add a shortcut", "new keybind hotkey custom app command launch");
    }
    if let Some(r) = c.vr(c.x0, y, end.saturating_sub(c.x0 + 8), SEG_H) {
        c.text(r, says, if st.note.is_empty() { N::dim() } else { N::fg() }, 13.0, 0.0, HAlign::Left);
    }
}

/// What a new one is for, and then its keys.
fn new_one(c: &mut Ctx, form: &Form, open: Option<&Open>) {
    c.group("New shortcut");
    if let Some(Open { about: About::New(new), step }) = open {
        let waits = matches!(step, Step::Waits(_));
        c.line(&new.name(), N::fg(), if waits { WAITS } else { "" });
        for bit in below(step, None, false) {
            let (x, w) = (c.x0, c.x1 - c.x0);
            small(c, &bit, (x, c.y), w);
            c.y += bit.height() as i32;
        }
        return;
    }
    c.field(c.x0, c.mid(c.y), c.x1 - c.x0, &form.typed, "An app, something xic does, or a command: Firefox, Mute, foot -e htop\u{2026}", true, Do::Field.act());
    c.y += ROW_I;
    for (k, new) in form.found().iter().enumerate() {
        let name = if matches!(new, New::Line(_)) { format!("Run \u{201c}{}\u{201d}", new.name()) } else { new.name() };
        // (Enter takes the first.)
        c.entry(&name, new.kind(), k == 0, Act::KeyPick(k as u8));
    }
}

fn plain(rect: Rect, bg: [u8; 4], radius: f32) -> Item {
    Item::Panel { rect, style: Style::default().bg(bg).radius(radius), tag: None }
}

/// What is said, or the buttons, from `x` on and `w` wide.
fn small(c: &mut Ctx, bit: &Bit, (x, y): (u32, i32), w: u32) {
    match bit {
        Bit::Said(words) => {
            if let Some(r) = c.vr(x, y, w, SAID) {
                c.text(r, words, N::fg(), 12.0, 0.0, HAlign::Left);
            }
        }
        Bit::Buttons(all) => {
            let mut x = x;
            for (label, what) in all {
                let w = c.fonts.measure(Family::Sans, label, 13.0, 0.0) + 28;
                c.button(x, y + 4, w, SEG_H - 2, label, what.act());
                x += w + 8;
            }
        }
        Bit::Line(..) | Bit::Slot(..) => {}
    }
}

/// A group on a card of its own, `w` wide.
fn card(c: &mut Ctx, group: &Group, (x, mut y): (u32, i32), w: u32) {
    let (left, inner) = (x + INSIDE, w - 2 * INSIDE);
    if let Some(r) = c.vr(left, y, inner, HEAD) {
        c.text(r, &group.name.to_uppercase(), N::small_on(&[]), 11.0, 1.5, HAlign::Left);
    }
    y += HEAD as i32;
    if let Some(r) = c.vr(x, y, w, group.inside()) {
        c.items.push(plain(r, N::hover_tint(), 14.0));
    }
    y += CARD_PAD;
    for (k, bit) in group.bits.iter().enumerate() {
        // What is open is on a ground of its own, with all that is under it.
        let more: u32 = group.bits[k + 1..].iter().take_while(|b| !matches!(b, Bit::Line(..))).map(Bit::height).sum();
        if matches!(bit, Bit::Line(..)) && more > 0 {
            c.open_at(y, LINE + more);
            if let Some(r) = c.vr(x + 4, y, w - 8, LINE + more) {
                c.items.push(plain(r, N::hover_tint(), 8.0));
            }
        }
        match bit {
            Bit::Line(line, at, waits) => {
                let target = at.map(|k| Act::KeyLine(k).target());
                let said = !*waits && line.slots.len() == 2 && line.caps.is_empty();
                under(c, (x, y), w, c.lit(&line.does), target);
                let end = if said { left + inner } else { pressed(c, &line.caps, *waits, (left + inner, y)) };
                if line.changed() {
                    let dot = Item::Pill { x: left as f32 - 9.0, y: y as f32 + LINE as f32 / 2.0 - 2.5, w: 5.0, h: 5.0, color: N::accent() };
                    c.items.extend(c.vr(left - 9, y, 5, LINE).map(|_| dot));
                }
                if let Some(r) = c.vr(left, y, end.saturating_sub(left + 4), LINE) {
                    c.text(r, &line.does, N::fg(), 13.0, 0.0, HAlign::Left);
                }
                c.name(y, group.name, &line.does, &format!("{} shortcut key", line.words()));
            }
            Bit::Slot(slot, k, waits) => {
                under(c, (x, y), w, 0.0, Some(Act::KeySlot(*k).target()));
                let caps: Vec<Cap> = slot.key.iter().flat_map(|key| list::caps(key)).map(Cap::Key).collect();
                let end = pressed(c, &caps, *waits, (left + inner, y));
                if let Some(r) = c.vr(left + 14, y, end.saturating_sub(left + 18), LINE) {
                    c.text(r, &slot.says, N::dim(), 13.0, 0.0, HAlign::Left);
                }
            }
            other => small(c, other, (left, y), inner),
        }
        y += bit.height() as i32;
    }
}

/// What is under a line: a light as it was gone to, and one as it is pointed
/// at, where it can be pressed.
fn under(c: &mut Ctx, (x, y): (u32, i32), w: u32, lit: f32, target: Option<Target>) {
    let Some(r) = c.vr(x + 4, y, w - 8, LINE) else { return };
    if lit > 0.0 {
        let [red, green, blue, _] = N::accent();
        c.items.push(plain(r, [red, green, blue, (lit * 90.0) as u8], 8.0));
    }
    if let Some(t) = target {
        if c.hover == Some(t) {
            c.items.push(plain(r, N::hover_tint(), 8.0));
        }
        c.hit(r, t);
    }
}

/// The keys at the right end of a line, up to `end`; where they begin.
fn pressed(c: &mut Ctx, caps: &[Cap], waits: bool, (mut end, y): (u32, i32)) -> u32 {
    if waits || caps.is_empty() {
        let (words, ink) = if waits { (WAITS, N::accent()) } else { ("No key", N::dim()) };
        let w = c.fonts.measure(Family::Sans, words, 12.0, 0.0) + 2;
        if let Some(r) = c.vr(end - w, y, w, LINE) {
            c.text(r, words, ink, 12.0, 0.0, HAlign::Right);
        }
        return end - w;
    }
    // From the right, the last of them first.
    for cap in caps.iter().rev() {
        let (said, is_key) = match cap {
            Cap::Key(key) => (key.as_str(), true),
            Cap::Between(words) => (*words, false),
        };
        let wide = c.fonts.measure(Family::Sans, said, 12.0, 0.0) + if is_key { 12 } else { 2 };
        let wide = if is_key { wide.max(CAP_H) } else { wide };
        end = end.saturating_sub(wide);
        if let Some(r) = c.vr(end, y + (LINE - CAP_H) as i32 / 2, wide, CAP_H) {
            if is_key {
                c.items.push(plain(r, N::track(), 6.0));
            }
            c.text(r, said, if is_key { N::fg_on(&[N::hover_tint(), N::track()]) } else { N::dim() }, 12.0, 0.0, HAlign::Center);
        }
        end = end.saturating_sub(4);
    }
    end
}
