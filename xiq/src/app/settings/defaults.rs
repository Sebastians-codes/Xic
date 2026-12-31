//! The page of the default applications: what opens links, folders and files,
//! and the terminal. A row's button has what it is now and opens the list of
//! those it can be. They are kept where every program looks for them
//! (`services::defaults`), and read anew each time the page is opened.

use super::*;
use crate::launcher::desktop;
use crate::services::defaults::{Places, Row, KINDS};
use std::rc::Rc;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

const BUTTON: std::ops::RangeInclusive<u32> = 120..=260;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Where they are kept.
    places: Places,
    /// As [`KINDS`] has them; none before the page was opened.
    rows: Rc<[Row]>,
    /// The one whose list is open.
    open: Option<usize>,
    /// Why the last choice was not kept.
    note: String,
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let st = &v.defaults;
    if !st.note.is_empty() {
        c.line("That could not be saved", N::fg(), "");
        c.line(&st.note, N::dim(), "");
    }
    for (k, kind) in KINDS.iter().enumerate() {
        if k == 1 {
            c.group("Open with");
        }
        let nothing = Row::default();
        let row = st.rows.get(k).unwrap_or(&nothing);
        let says = match (k, row.choices.is_empty() && !st.rows.is_empty()) {
            (_, true) => "nothing that is installed does this",
            (0, _) if v.xic.is_some() => "Super+Enter, and programs that run in one",
            _ => kind.says,
        };
        let y = c.y;
        c.label(y, kind.name, says);
        c.also(kind.words);
        if !row.choices.is_empty() {
            let now = row.now.as_deref().unwrap_or("Choose\u{2026}");
            let w = (c.fonts.measure(Family::Sans, now, 13.0, 0.0) + 32).clamp(*BUTTON.start(), *BUTTON.end());
            let shown = c.fonts.elide(Family::Sans, now, 13.0, w - 24);
            c.button(c.x1 - w, c.mid(y), w, SEG_H, &shown, Act::DefaultOpen(k as u8));
        }
        c.y += ROW_I;
        if st.open == Some(k) {
            for (n, choice) in row.choices.iter().enumerate().take(MOST) {
                c.entry(&choice.name, &choice.says, row.on == Some(n), Act::DefaultTake(k as u8, n as u8));
            }
            c.open_at(y, (c.y - y) as u32);
        }
    }
}

/// (An act tells which by one byte.)
const MOST: usize = 256;

/// The page is opened, or something was chosen: what there is now.
pub(super) fn refresh(app: &mut AppState) {
    let st = &mut app.settings_defaults;
    if st.places == Places::default() {
        st.places = Places::here();
    }
    st.rows = st.places.rows(&desktop::scan_in(&st.places.data, &st.places.desktops)).into();
}

fn press(app: &mut AppState, act: Act, _: usize, _: &str) -> bool {
    let st = &mut app.settings_defaults;
    match act {
        Act::DefaultOpen(k) => {
            st.open = if st.open == Some(k as usize) { None } else { Some(k as usize) };
            st.note.clear();
            seen(app);
        }
        Act::DefaultTake(k, n) => {
            let Some(id) = st.rows.get(k as usize).and_then(|r| r.choices.get(n as usize)).map(|c| c.id.clone()) else { return false };
            let apps = desktop::scan_in(&st.places.data, &st.places.desktops);
            let kept = match apps.iter().find(|a| a.id == id) {
                Some(app) => st.places.choose(k as usize, app),
                None => Err("it is not installed any more".into()),
            };
            (st.open, st.note) = (None, kept.err().unwrap_or_default());
            refresh(app);
        }
        _ => return false,
    }
    true
}

/// Scrolls to where the open list is seen whole, or its beginning.
fn seen(app: &mut AppState) {
    let (Some(i), Some(fonts)) = (app.settings, app.fonts.as_ref()) else { return };
    let v = app.settings_view(i);
    let room = shell::viewport(&v).h;
    if let Some((top, end)) = shell::page(&v, PAGE_DEFAULTS, None, (fonts, &SetAnim::default()), 0).open {
        app.settings_scroll = app.settings_scroll.max(end.saturating_sub(room)).min(top);
    }
}

#[cfg(test)]
pub(super) mod tests;
