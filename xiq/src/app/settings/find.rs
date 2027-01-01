//! Looking for a setting by its name: typing anywhere on the panel begins it.
//! Nobody lists the names: each page is laid out unseen, and its rows tell
//! theirs.

use super::*;
use crate::launcher::Key;

/// What is being looked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Find {
    /// Keys go to the field.
    pub on: bool,
    pub text: String,
    /// Which of those found is chosen.
    pub pick: usize,
    /// The row that was gone to, which lights up.
    pub flash: Option<String>,
}

/// A row by its name, and where it is on its page; `at` is none for a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub page: u8,
    pub group: String,
    pub name: String,
    pub sub: String,
    /// More words it is found by.
    pub also: String,
    pub at: Option<u32>,
}

impl Name {
    /// How well it answers: less is better, none not at all. Every word has to
    /// be somewhere.
    fn answers(&self, words: &[String]) -> Option<u32> {
        let has = |s: &str, w: &str| s.to_lowercase().contains(w);
        let page = PAGES[self.page as usize].name;
        let of = |w: &String| {
            let name = self.name.to_lowercase();
            match () {
                _ if name.starts_with(w.as_str()) => Some(0),
                _ if name.split(' ').any(|n| n.starts_with(w.as_str())) => Some(1),
                _ if name.contains(w.as_str()) => Some(2),
                _ if has(&self.also, w) || has(&self.sub, w) => Some(3),
                _ if has(&self.group, w) || has(page, w) => Some(4),
                _ => None,
            }
        };
        words.iter().map(of).sum()
    }

    /// Where it is, in words.
    fn place(&self) -> String {
        let page = PAGES[self.page as usize].name;
        match (self.at, self.group.is_empty()) {
            (None, _) => "page".into(),
            (_, true) => page.into(),
            _ => format!("{page} \u{203a} {}", self.group),
        }
    }
}

/// Every page there is and every row on them.
fn all(v: &View, fonts: &FontSet) -> Vec<Name> {
    let mut names: Vec<Name> = Vec::new();
    for p in pages(v.compositor()) {
        let Sheet { name, words, .. } = &PAGES[p as usize];
        names.push(Name { page: p, group: String::new(), name: name.to_string(), sub: String::new(), also: words.to_string(), at: None });
        let rows = shell::page(v, p, None, (fonts, &SetAnim::default()), 0).names;
        names.extend(rows);
    }
    names
}

/// What answers to what is typed, the best first.
pub fn found(v: &View, fonts: &FontSet) -> Vec<Name> {
    let words: Vec<String> = v.find.text.to_lowercase().split_whitespace().map(String::from).collect();
    let mut found: Vec<(u32, Name)> = all(v, fonts).into_iter().filter_map(|n| Some((n.answers(&words)?, n))).collect();
    found.sort_by_key(|(how, _)| *how);
    found.into_iter().map(|(_, n)| n).take(MOST).collect()
}

/// (An act tells which by one byte.)
const MOST: usize = 60;

/// Lists them.
pub(super) fn layout(c: &mut Ctx, v: &View) {
    let found = found(v, c.fonts);
    if found.is_empty() {
        c.label(c.y, "Nothing is called that", "try another word, or Escape to go back");
        c.y += ROW_I;
    }
    for (k, n) in found.iter().enumerate() {
        let (t, y) = (Act::Found(k as u8).target(), c.y);
        if let Some(r) = c.vr(X0 - CARD_X + 4, y, X1 - X0 + 2 * CARD_X - 8, ROW_H) {
            if c.hover == Some(t) || v.find.pick == k {
                let bg = if v.find.pick == k { N::sel_tint() } else { N::hover_tint() };
                c.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius(10.0), tag: None });
            }
            c.hit(r, t);
        }
        if let Some(rect) = c.vr(c.x0, y + (ROW_I - 18) / 2, 18, 18) {
            c.items.push(Item::Icon { rect, icon: PAGES[n.page as usize].icon, color: PAGES[n.page as usize].ink() });
        }
        if let Some(r) = c.vr(c.x0 + 32, y, 290, ROW_H) {
            c.text(r, &n.name, N::fg(), 14.0, 0.0, HAlign::Left);
        }
        if let Some(r) = c.vr(c.x0 + 330, y, c.x1 - c.x0 - 330, ROW_H) {
            c.text(r, &n.place(), N::dim(), 12.0, 0.0, HAlign::Right);
        }
        c.y += ROW_I;
    }
}

impl AppState {
    /// Goes to a row that was found.
    pub(super) fn settings_go(&mut self, k: usize) {
        let (Some(i), Some(fonts)) = (self.settings, self.fonts.as_ref()) else { return };
        let v = self.settings_view(i);
        let Some(n) = found(&v, fonts).into_iter().nth(k) else { return };
        self.settings_show(n.page);
        // (Not at the very top, so that what it belongs to is seen too.)
        let above = shell::viewport(&v).h / 3;
        self.settings_scroll = n.at.map_or(0, |at| at.saturating_sub(above));
        self.settings_find = Find { flash: n.at.map(|_| n.name), ..Default::default() };
        self.settings_anim.flash();
    }

    /// A key while something is looked for.
    pub(super) fn settings_find_key(&mut self, k: Key) {
        let find = &mut self.settings_find;
        let picks = matches!(k, Key::Up | Key::Down);
        match k {
            Key::Text(t) => find.text.push_str(&t),
            Key::Backspace => drop(find.text.pop()),
            Key::BackWord => {
                let kept = find.text.trim_end().rfind(' ').map_or(0, |at| at + 1);
                find.text.truncate(kept);
            }
            Key::BackAll => find.text.clear(),
            Key::Up => find.pick = find.pick.saturating_sub(1),
            Key::Down => find.pick += 1,
            Key::Enter => {
                let pick = find.pick;
                return self.settings_go(pick);
            }
            _ => return,
        }
        if !picks {
            find.pick = 0;
            self.settings_scroll = 0;
        }
        self.settings_pick_seen();
    }

    /// The chosen one is one of those there are, and in sight.
    fn settings_pick_seen(&mut self) {
        let (Some(i), Some(fonts)) = (self.settings, self.fonts.as_ref()) else { return };
        let v = self.settings_view(i);
        let last = found(&v, fonts).len().saturating_sub(1);
        self.settings_find.pick = self.settings_find.pick.min(last);
        let (top, seen) = (self.settings_find.pick as u32 * ROW_H, shell::viewport(&v).h);
        self.settings_scroll = self.settings_scroll.min(top).max((top + ROW_H + 2 * CARD_PAD as u32).saturating_sub(seen));
    }
}
