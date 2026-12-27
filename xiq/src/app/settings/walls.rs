//! Which folder the wallpapers come from: a row that says so and, while
//! another is looked for, a field for its path with the folders that are there
//! under it. The disk is read as something is pressed or typed, never as the
//! page is drawn.

use super::*;
use crate::app::wallpaper::WallSettings;
use crate::launcher::Key;
use crate::services::wallpaper::list;
use std::path::{Path, PathBuf};

/// So many folders are listed: typing finds the others.
const MOST: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The folder in use, as a person writes it, and how many pictures it has.
    now: (String, usize),
    look: Option<Look>,
}

/// Looking for another one.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    typed: String,
    /// How many pictures are in the folder that is typed; none: there is no
    /// such folder.
    pictures: Option<usize>,
    /// The folders that what is typed can go on to, and their pictures.
    there: Vec<(String, usize)>,
    /// So many more there are than those.
    more: usize,
}

/// The folder that is typed: from the root, or from home with a `~`.
fn path_of(typed: &str, home: &Path) -> Option<PathBuf> {
    let path = match typed.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) => home.join(rest.strip_prefix('/')?.trim_start_matches('/')),
        None => PathBuf::from(typed),
    };
    // (Without what is doubled or at the end.)
    path.is_absolute().then(|| path.components().collect())
}

/// That folder as a person writes it.
fn said(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// The same, to go on from.
fn into(path: &Path, home: &Path) -> String {
    let said = said(path, home);
    if said.ends_with('/') { said } else { said + "/" }
}

impl Look {
    fn at(typed: String, home: &Path) -> Self {
        let (dir, begun) = typed.split_at(typed.rfind('/').map_or(0, |i| i + 1));
        let begins = |name: &String| name.to_lowercase().starts_with(&begun.to_lowercase()) && (begun.starts_with('.') || !name.starts_with('.'));
        let entries = path_of(dir, home).and_then(|dir| std::fs::read_dir(dir).ok());
        let mut there: Vec<(String, usize)> = entries
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.file_name().into_string().ok().filter(begins)?, e.path())))
            .filter(|(_, path)| path.is_dir())
            .map(|(name, path)| (name, list(&path).len()))
            .collect();
        // Those with pictures first.
        there.sort_by_key(|(name, pictures)| (*pictures == 0, name.to_lowercase()));
        let more = there.len().saturating_sub(MOST);
        there.truncate(MOST);
        let pictures = path_of(&typed, home).filter(|p| p.is_dir()).map(|p| list(&p).len());
        Self { typed, pictures, there, more }
    }

    /// What is typed once the `k`th folder is gone into.
    fn on_to(&self, k: usize) -> Option<String> {
        let dir = &self.typed[..self.typed.rfind('/')? + 1];
        Some(format!("{dir}{}/", self.there.get(k)?.0))
    }

    /// And once the one around it is.
    fn up(&self, home: &Path) -> Option<String> {
        Some(into(path_of(&self.typed, home)?.parent()?, home))
    }
}

fn pictures(n: usize) -> String {
    match n {
        0 => "no pictures".into(),
        1 => "1 picture".into(),
        n => format!("{n} pictures"),
    }
}

pub(super) fn rows(c: &mut Ctx, v: &View) {
    let State { now: (folder, n), look } = &v.walls;
    let sub = if folder.is_empty() { String::new() } else { format!("{folder} \u{b7} {}", pictures(*n)) };
    c.push("Wallpaper folder", &sub, (if look.is_some() { "Cancel" } else { "Change\u{2026}" }, 110), Act::FolderChange);
    c.also("where wallpapers come from source directory path location pictures background");
    let Some(look) = look else { return };

    c.field(c.x0, c.mid(c.y), c.x1 - c.x0, &look.typed, "~/Pictures/", true, Act::FolderField);
    c.y += ROW_I;

    // What is there, and what to do about it.
    let (y, w) = (c.y, 84);
    let has = look.pictures.is_some_and(|n| n > 0);
    let buttons = [("Up", Act::FolderUp, true), ("Usual", Act::FolderUsual, true), ("Use it", Act::FolderUse, has)];
    for (k, (name, act, _)) in buttons.into_iter().enumerate().filter(|(_, b)| b.2) {
        c.button(c.x1 - (3 - k as u32) * (w + 8) + 8, c.mid(y), w, SEG_H, name, act);
    }
    let here = look.pictures.map_or("There is no such folder".into(), |n| format!("{} in it", pictures(n)));
    line(c, y, (&here, if has { N::fg() } else { N::dim() }), "");
    c.y += ROW_I;

    for (k, (name, n)) in look.there.iter().enumerate() {
        let (y, t) = (c.y, Act::FolderInto(k as u8).target());
        if let Some(r) = c.vr(X0 - CARD_X + 4, y, X1 - X0 + 2 * CARD_X - 8, ROW_H) {
            if c.hover == Some(t) {
                c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::hover_tint()).radius(10.0), tag: None });
            }
            c.hit(r, t);
        }
        line(c, y, (name, N::fg()), &if *n > 0 { pictures(*n) } else { String::new() });
        c.y += ROW_I;
    }
    if look.more > 0 {
        line(c, c.y, (&format!("and {} more: type how its name begins", look.more), N::dim()), "");
        c.y += ROW_I;
    }
}

/// Words on a row, and some at its end. (Not a setting's name, which the search
/// would find.)
fn line(c: &mut Ctx, y: i32, (words, ink): (&str, [u8; 4]), end: &str) {
    if let Some(r) = c.vr(c.x0, y, 400, ROW_H) {
        c.text(r, words, ink, 14.0, 0.0, HAlign::Left);
    }
    if let Some(r) = c.vr(c.x1 - 200, y, 200, ROW_H).filter(|_| !end.is_empty()) {
        c.text(r, end, N::dim(), 12.0, 0.0, HAlign::Right);
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Reads what there is of the folder in use; no other is looked for.
pub(super) fn refresh(app: &mut AppState) {
    let dir = &app.wall.dir;
    app.settings_walls = State { now: (said(dir, &home()), list(dir).len()), look: None };
}

pub(super) fn press(app: &mut AppState, act: Act) -> bool {
    let home = home();
    let st = &mut app.settings_walls;
    let to = match (act, &st.look) {
        (Act::FolderChange, None) => Some("~/".into()),
        (Act::FolderChange, Some(_)) => {
            st.look = None;
            return true;
        }
        (Act::FolderUsual, Some(_)) => Some(into(&WallSettings::default_dir(), &home)),
        (Act::FolderUp, Some(look)) => look.up(&home),
        (Act::FolderInto(k), Some(look)) => look.on_to(k as usize),
        (Act::FolderUse, Some(look)) => {
            if path_of(&look.typed, &home).is_some_and(|dir| app.wallpapers_from(dir)) {
                refresh(app);
            }
            return true;
        }
        _ => return false,
    };
    if let Some(typed) = to {
        st.look = Some(Look::at(typed, &home));
    }
    true
}

pub(super) fn key(app: &mut AppState, k: Key) -> bool {
    let Some(look) = &app.settings_walls.look else { return false };
    let mut typed = look.typed.clone();
    match k {
        Key::Text(t) => typed.push_str(&t),
        Key::Backspace => drop(typed.pop()),
        // (A word is a folder.)
        Key::BackWord => typed.truncate(typed.trim_end_matches('/').rfind('/').map_or(0, |i| i + 1)),
        Key::BackAll => typed.clear(),
        Key::Tab => return press(app, Act::FolderInto(0)),
        Key::Enter => return press(app, Act::FolderUse),
        _ => return false,
    }
    app.settings_walls.look = Some(Look::at(typed, &home()));
    true
}

#[cfg(test)]
pub(super) mod tests;
