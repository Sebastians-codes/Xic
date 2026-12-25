//! Files to choose from, as music for a clip or a sound for the board: searched
//! by typing, and each to be listened to first.

use std::path::{Path, PathBuf};

use super::page::Page;
use super::*;
use crate::launcher::Key;
use crate::services::xlip::song::File;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

const ROW: u32 = 30;

#[derive(Debug, Default)]
pub struct Files {
    /// `None` until they are found.
    pub all: Option<Vec<File>>,
    typed: String,
    pub at: usize,
    /// It is being looked at, to be taken.
    pub asked: Option<PathBuf>,
}

/// What can be done with them: with the `k`th that is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    Cancel,
    Listen(u16),
    Take(u16),
}

impl Files {
    /// Those with every word that is typed in their name or folder's.
    pub fn shown(&self) -> Vec<&File> {
        let words: Vec<String> = self.typed.to_lowercase().split_whitespace().map(String::from).collect();
        let fits = |f: &&File| {
            let name = format!("{} {}", f.name, f.folder).to_lowercase();
            words.iter().all(|w| name.contains(w))
        };
        self.all.iter().flatten().filter(fits).collect()
    }

    /// The `k`th of them, at which one is then.
    pub fn choose(&mut self, k: u16) -> Option<PathBuf> {
        let path = self.shown().get(k as usize).map(|f| f.path.clone())?;
        self.at = k as usize;
        Some(path)
    }

    pub fn go(&mut self, by: isize) {
        let last = self.shown().len().saturating_sub(1);
        self.at = self.at.saturating_add_signed(by).min(last);
    }

    fn write(&mut self, change: impl FnOnce(&mut String)) {
        change(&mut self.typed);
        self.at = 0;
    }

    /// A key; what is asked for with it.
    pub fn key(&mut self, key: &Key) -> Option<Pressed> {
        let k = self.at.min(u16::MAX as usize) as u16;
        match key {
            Key::Text(t) => self.write(|w| w.push_str(t)),
            Key::Backspace => self.write(|w| {
                w.pop();
            }),
            Key::BackWord => self.write(|w| {
                let left = w.trim_end();
                *w = left.rfind(' ').map_or(String::new(), |at| left[..=at].into());
            }),
            Key::BackAll => self.write(String::clear),
            Key::Up => self.go(-1),
            Key::Down => self.go(1),
            Key::PageUp => self.go(-8),
            Key::PageDown => self.go(8),
            Key::Right => return Some(Pressed::Listen(k)),
            Key::Enter => return Some(Pressed::Take(k)),
            Key::Escape => return Some(Pressed::Cancel),
            _ => {}
        }
        None
    }

    /// They in a column, under `head`; `none` is said where there are none.
    /// The one at `heard` is listened to.
    pub fn draw<A: Copy + Into<Target>>(&self, page: &mut Page<A>, r: Rect, (head, none, note): (&str, &str, &str), heard: Option<&Path>, act: impl Fn(Pressed) -> A) {
        page.text(Rect::new(r.x, r.y, r.w - 90, 28), head, N::fg(), 18.0, HAlign::Left);
        page.button(Rect::new(r.right() - 80, r.y, 80, 28), "Cancel", act(Pressed::Cancel), false);
        let field = Rect::new(r.x, r.y + 38, r.w, 32);
        page.panel(field, N::field_tint(), 10.0);
        let (typed, color) = if self.typed.is_empty() { ("Type to search\u{2026}".into(), N::dim()) } else { (format!("{}\u{2502}", self.typed), N::fg()) };
        page.text(Rect::new(field.x + 12, field.y, field.w - 20, field.h), &typed, color, 13.0, HAlign::Left);
        let list = Rect::new(r.x, field.bottom() + 8, r.w, (r.bottom() - 22).saturating_sub(field.bottom() + 8));
        let shown = self.shown();
        let empty = match &self.all {
            None => "Looking for them\u{2026}",
            Some(all) if all.is_empty() => none,
            Some(_) if shown.is_empty() => "Nothing is called that",
            _ => "",
        };
        if !empty.is_empty() {
            page.text(Rect { h: 40, ..list }, empty, N::dim(), 13.0, HAlign::Left);
        }
        let room = (list.h / ROW).max(1) as usize;
        // The one it is at is always among them.
        let first = (self.at + 1).saturating_sub(room.div_ceil(2) + room / 4).min(shown.len().saturating_sub(room));
        for (row, (k, file)) in shown.iter().enumerate().skip(first).take(room).enumerate() {
            let line = Rect::new(list.x, list.y + row as u32 * ROW, list.w, ROW - 2);
            self.line(page, line, k, file, heard == Some(&file.path), &act);
        }
        let count = if shown.is_empty() { "" } else { "\u{25b6} or the right arrow plays one first" };
        page.text(Rect::new(r.x, r.bottom() - 20, r.w, 20), if note.is_empty() { count } else { note }, N::dim(), 12.0, HAlign::Left);
    }

    fn line<A: Copy + Into<Target>>(&self, page: &mut Page<A>, line: Rect, k: usize, file: &File, heard: bool, act: &impl Fn(Pressed) -> A) {
        let on = k == self.at;
        let k = k.min(u16::MAX as usize) as u16;
        let (take, listen) = (act(Pressed::Take(k)), act(Pressed::Listen(k)));
        let fill = if on { N::accent() } else if page.over(take) { N::press_tint() } else { N::hover_tint() };
        page.panel(line, fill, 8.0);
        let (ink, soft) = if on { (N::on_accent(), N::on_accent()) } else { (N::fg(), N::dim()) };
        let asked = self.asked.as_ref() == Some(&file.path);
        let from = if asked { "Reading\u{2026}" } else { &file.folder };
        let w = (page.fonts.measure(Family::Sans, from, 11.0, 0.0) + 4).min(line.w / 3);
        page.text(Rect::new(line.right() - 10 - w, line.y, w, line.h), from, soft, 11.0, HAlign::Right);
        // To hear it before it is taken.
        let ear = Rect::new(line.x, line.y, 30, line.h);
        let icon = if heard { Icon::Pause } else { Icon::Play };
        page.items.push(Item::Icon { rect: Rect::new(ear.x + 10, ear.y + 8, 12, 12), icon, color: if page.over(listen) || heard { ink } else { soft } });
        page.hit(ear, ear, listen);
        page.text(Rect::new(ear.right(), line.y, line.w - 50 - w, line.h), &file.name, ink, 13.0, HAlign::Left);
        page.hit(Rect::new(ear.right(), line.y, line.w - ear.w, line.h), line, take);
    }
}
