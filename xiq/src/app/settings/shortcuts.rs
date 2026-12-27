//! Every shortcut there is on xic, on a page of its own: opened by `?`, by the
//! button beside the cross or from the sidebar, and found by what one does or by
//! its keys. xic has the list (`xic/shortcuts.txt`), which its tests hold
//! against what its keys do; those that the user chose are said as xic tells
//! them, and the soundboard's are its own.

use super::*;
use crate::services::compositor::Setting;

pub(super) const PAGE: PageMod = PageMod { layout, press: no_press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

const LIST: &str = include_str!("../../../../xic/shortcuts.txt");
/// What holds for many of them.
const NOTES: [&str; 2] = ["The arrows do as H J K L do, but where windows float: there Super and an arrow place the window.", "Past the last window down or up, J and K go on to the next workspace."];
const NOTE_H: u32 = 20;
/// A line, a card's heading, and what is between two cards.
const LINE: u32 = 28;
const HEAD: u32 = 30;
const APART: u32 = 16;
const INSIDE: u32 = 14;
const CAP_H: u32 = 20;

/// What is pressed, and what that does.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    does: String,
    keys: String,
}

struct Group {
    name: String,
    rows: Vec<Row>,
}

impl Group {
    fn height(&self) -> u32 {
        HEAD + self.rows.len() as u32 * LINE + 2 * CARD_PAD as u32 + APART
    }
}

/// A key of the user's as it is said here.
fn said(key: &str) -> String {
    key.split('+').map(|part| if part == "Mod" { "Super" } else { part }).collect::<Vec<_>>().join("+")
}

/// Those there are with xic's settings as they are `told`, and with the
/// soundboard's `sounds`, each by its key.
fn all(told: &[Setting], sounds: &[(String, String)]) -> Vec<Group> {
    let value = |name: &str| told.iter().find(|s| s.name == name).map(|s| s.value.as_str());
    let mut groups: Vec<Group> = Vec::new();
    for line in LIST.lines().filter(|l| !l.is_empty()) {
        if let Some(name) = line.strip_prefix("# ") {
            groups.push(Group { name: name.into(), rows: Vec::new() });
            continue;
        }
        let mut parts = line.split(" | ");
        let (Some(does), Some(keys), Some(group)) = (parts.next(), parts.next(), groups.last_mut()) else { continue };
        // (With what it is for switched off, a key does nothing.)
        if parts.next().is_some_and(|with| value(with) == Some("off")) {
            continue;
        }
        let keys = match keys.strip_prefix('{').and_then(|k| k.strip_suffix('}')) {
            Some(chosen) => match value(chosen) {
                None | Some("" | "none") => continue,
                Some(key) => said(key),
            },
            None => keys.to_string(),
        };
        group.rows.push(Row { does: does.into(), keys });
    }
    let rows: Vec<Row> = sounds.iter().map(|(key, name)| Row { does: name.clone(), keys: said(key) }).collect();
    if !rows.is_empty() {
        groups.push(Group { name: "Soundboard".into(), rows });
    }
    groups
}

/// The keys of a row, one by one, and what is only between two of them.
fn caps(keys: &str) -> Vec<(&str, bool)> {
    let mut caps = Vec::new();
    for part in keys.split('+') {
        for of in part.split('/') {
            match of.split_once('\u{2013}') {
                Some((from, to)) => caps.extend([(from, true), ("\u{2013}", false), (to, true)]),
                None => caps.push((of, true)),
            }
        }
    }
    caps
}

/// How many of the groups are in the left of the two columns: as is lowest.
fn split(groups: &[Group]) -> usize {
    let high = |of: &[Group]| of.iter().map(Group::height).sum::<u32>();
    (0..=groups.len()).min_by_key(|&k| high(&groups[..k]).max(high(&groups[k..]))).unwrap_or(0)
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let mut top = c.y - CARD_PAD;
    for note in NOTES {
        if let Some(r) = c.vr(c.x0, top, c.x1 - c.x0, NOTE_H) {
            c.text(r, note, N::dim(), 12.0, 0.0, HAlign::Left);
        }
        top += NOTE_H as i32;
    }
    let groups = all(v.xic.as_deref().unwrap_or(&[]), &v.sounds);
    let (left, right) = groups.split_at(split(&groups));
    let w = (X1 - X0 + 2 * CARD_X - APART) / 2;
    top += 8;
    let mut end = top;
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

/// A group on a card of its own, `w` wide.
fn card(c: &mut Ctx, group: &Group, (x, mut y): (u32, i32), w: u32) {
    let plain = |rect, bg, radius| Item::Panel { rect, style: Style::default().bg(bg).radius(radius), tag: None };
    let (left, inner) = (x + INSIDE, w - 2 * INSIDE);
    if let Some(r) = c.vr(left, y, inner, HEAD) {
        c.text(r, &group.name.to_uppercase(), N::small_on(&[]), 11.0, 1.5, HAlign::Left);
    }
    y += HEAD as i32;
    if let Some(r) = c.vr(x, y, w, group.rows.len() as u32 * LINE + 2 * CARD_PAD as u32) {
        c.items.push(plain(r, N::hover_tint(), 14.0));
    }
    y += CARD_PAD;
    for row in &group.rows {
        let lit = c.lit(&row.does);
        if let Some(r) = c.vr(x + 4, y, w - 8, LINE).filter(|_| lit > 0.0) {
            let [red, green, blue, _] = N::accent();
            c.items.push(plain(r, [red, green, blue, (lit * 90.0) as u8], 8.0));
        }
        // From the right, the last of them first.
        let mut end = left + inner;
        for (cap, is_key) in caps(&row.keys).into_iter().rev() {
            let wide = c.fonts.measure(Family::Sans, cap, 12.0, 0.0) + if is_key { 12 } else { 2 };
            let wide = if is_key { wide.max(CAP_H) } else { wide };
            end = end.saturating_sub(wide);
            if let Some(r) = c.vr(end, y + (LINE - CAP_H) as i32 / 2, wide, CAP_H) {
                if is_key {
                    c.items.push(plain(r, N::track(), 6.0));
                }
                c.text(r, cap, if is_key { N::fg_on(&[N::hover_tint(), N::track()]) } else { N::dim() }, 12.0, 0.0, HAlign::Center);
            }
            end = end.saturating_sub(4);
        }
        if let Some(r) = c.vr(left, y, end.saturating_sub(left + 4), LINE) {
            c.text(r, &row.does, N::fg(), 13.0, 0.0, HAlign::Left);
        }
        c.name(y, &group.name, &row.does, &format!("{} shortcut key", row.keys.replace('+', " ")));
        y += LINE as i32;
    }
}

fn no_press(_: &mut AppState, _: Act, _: usize, _: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::super::tests::{fonts, one_monitor, told, view, whole};
    use super::*;

    fn rows(told: &[Setting], sounds: &[(String, String)]) -> Vec<Row> {
        all(told, sounds).into_iter().flat_map(|g| g.rows).collect()
    }

    fn keys<'a>(rows: &'a [Row], does: &str) -> Vec<&'a str> {
        rows.iter().filter(|r| r.does == does).map(|r| r.keys.as_str()).collect()
    }

    #[test]
    fn those_the_user_chose_are_said_as_they_are_and_none_that_does_nothing() {
        let mut told = told();
        let mut set = |name: &str, value: &str| match told.iter_mut().find(|s| s.name == name) {
            Some(s) => s.value = value.into(),
            None => told.push(Setting { name: name.into(), value: value.into(), ..told[0].clone() }),
        };
        set("clip-key", "Mod+Alt+F9");
        set("clips", "on");
        set("super-launcher", "on");
        let some = rows(&told, &[("Num1".into(), "Wow".into())]);
        assert_eq!(keys(&some, "Save a game's last seconds"), ["Super+Alt+F9"]);
        assert_eq!(keys(&some, "Launcher"), ["Super", "Super+Backspace"]);
        assert_eq!(keys(&some, "Wow"), ["Num1"]);
        for (name, value) in [("clips", "off"), ("super-launcher", "off")] {
            told.iter_mut().find(|s| s.name == name).unwrap().value = value.into();
        }
        let fewer = rows(&told, &[]);
        assert!(keys(&fewer, "Save a game's last seconds").is_empty());
        assert_eq!(keys(&fewer, "Launcher"), ["Super+Backspace"]);
    }

    #[test]
    fn keys_are_apart_and_what_is_between_two_is_none() {
        let of = |keys| caps(keys).into_iter().map(|(cap, _)| cap).collect::<Vec<_>>();
        assert_eq!(of("Super+Shift+H/L"), ["Super", "Shift", "H", "L"]);
        assert_eq!(of("Super+Shift+,/."), ["Super", "Shift", ",", "."]);
        assert_eq!(caps("Super+1\u{2013}0")[1..], [("1", true), ("\u{2013}", false), ("0", true)]);
    }

    #[test]
    fn every_one_of_them_is_there_and_none_on_another() {
        let f = fonts();
        let v = View { xic: Some(told()), sounds: vec![("Num1".into(), "Wow".into())], ..view(1) };
        let (items, hits, names) = whole(&v, PAGE_SHORTCUTS, &f);
        assert!(hits.is_empty());
        assert_eq!(names.len(), rows(&told(), &v.sounds).len());
        let words: Vec<Rect> = items.iter().filter_map(|i| if let Item::Text { rect, .. } = i { Some(*rect) } else { None }).collect();
        for (k, a) in words.iter().enumerate() {
            for b in &words[k + 1..] {
                let both = Rect::intersect(*a, *b);
                assert!(both.w == 0 || both.h == 0, "{a:?} is on {b:?}");
            }
        }
    }

    #[test]
    fn a_question_mark_opens_them_and_goes_back() {
        let mut app = one_monitor();
        app.settings = Some(0);
        app.backend = Some(screens::tests::xic(told(), Default::default(), Vec::new(), true));
        app.settings_show(PAGE_BAR);
        let ask = |app: &mut AppState| app.settings_key(crate::launcher::Key::Text("?".into()));
        ask(&mut app);
        assert_eq!((app.settings_page, app.settings_find.on), (PAGE_SHORTCUTS, false));
        ask(&mut app);
        assert_eq!(app.settings_page, PAGE_BAR);
        app.settings_press(Act::Keys.target());
        assert_eq!(app.settings_page, PAGE_SHORTCUTS);
    }
}
