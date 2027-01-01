//! The page of what one copies on xic: whether that is kept, how long and how
//! much, which are settings of xic as on other pages, and the programs nothing
//! is ever kept from. Those are chosen from the ones that are open: nobody has
//! to know what a program calls itself.

use super::*;
use crate::launcher::{desktop::App, match_app};
use std::rc::Rc;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag: xic::PAGE.drag, capture: super::no_capture };

/// xic's setting: app ids with commas between them, or `none`.
const EXCEPT: &str = "copies-except";
/// So many it takes, and so long each.
const MOST: usize = 32;
const LONGEST: usize = 128;

#[derive(Clone, Debug, PartialEq)]
struct Program {
    /// What it calls itself, and what a person calls it.
    app_id: String,
    name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Those left out as the page was opened and those that had a window then,
    /// each by its name. One that is let back in stays listed.
    programs: Rc<[Program]>,
}

fn left_out(value: &str) -> Vec<&str> {
    value.split(',').map(str::trim).filter(|p| !p.is_empty() && *p != "none").collect()
}

/// As xic has it: the last part of an app id is enough.
fn means(entry: &str, app_id: &str) -> bool {
    let end = app_id.rsplit('.').next().unwrap_or(app_id);
    entry.eq_ignore_ascii_case(app_id) || entry.eq_ignore_ascii_case(end)
}

fn listed(out: &[&str], open: &[&str], apps: &[App]) -> Vec<Program> {
    let mut all: Vec<Program> = Vec::new();
    for app_id in out.iter().chain(open) {
        let fits = (1..=LONGEST).contains(&app_id.len()) && !app_id.contains(',') && !app_id.chars().any(char::is_control);
        let there = |p: &Program| means(&p.app_id, app_id) || means(app_id, &p.app_id);
        if fits && !all.iter().any(there) {
            let name = match_app(apps, app_id).map_or(*app_id, |k| &apps[k].name);
            all.push(Program { app_id: app_id.to_string(), name: name.to_string() });
        }
    }
    all.sort_by_key(|p| p.name.to_lowercase());
    all
}

/// The setting with that program left out, or no longer; `None` if there can
/// be no more.
fn switched(value: &str, app_id: &str) -> Option<String> {
    let mut out = left_out(value);
    let before = out.len();
    out.retain(|entry| !means(entry, app_id));
    if out.len() == before {
        if before == MOST {
            return None;
        }
        out.push(app_id);
    }
    Some(if out.is_empty() { "none".into() } else { out.join(",") })
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let told = v.xic.as_deref().unwrap_or(&[]);
    let Some(except) = told.iter().find(|s| s.name == EXCEPT) else {
        c.label(c.y, "Nothing to choose yet", "the xic that runs is an older one: sign out and in again");
        c.y += ROW_I;
        return;
    };
    xic::rows(c, told, v);
    c.group("Never keep copies from");
    let out = left_out(&except.value);
    for (k, p) in v.copies.programs.iter().enumerate().take(u8::MAX as usize) {
        let sub = if p.name.eq_ignore_ascii_case(&p.app_id) { "" } else { &p.app_id };
        c.toggle(&p.name, sub, out.iter().any(|entry| means(entry, &p.app_id)), Act::CopiesFrom(k as u8));
    }
    c.label(c.y, "Another program", "open it, then come back here: what is open is listed");
    c.also("clipboard copies exclude except ignore private password manager");
    c.y += ROW_I;
}

pub(super) fn refresh(app: &mut AppState) {
    let apps = app.dock_apps_now();
    let Some(except) = app.backend.as_ref().and_then(|b| b.settings().iter().find(|s| s.name == EXCEPT)) else { return };
    let open: Vec<&str> = app.model.comp.windows.iter().map(|w| w.app_id.as_str()).collect();
    app.settings_copies = State { programs: listed(&left_out(&except.value), &open, &apps).into() };
}

fn press(app: &mut AppState, act: Act, i: usize, name: &str) -> bool {
    let Act::CopiesFrom(k) = act else { return xic::press(app, act, i, name) };
    let Some(program) = app.settings_copies.programs.get(k as usize) else { return false };
    let Some(backend) = app.backend.as_mut() else { return false };
    let Some(now) = backend.settings().iter().find(|s| s.name == EXCEPT) else { return false };
    if let Some(value) = switched(&now.value, &program.app_id) {
        backend.keep_setting(EXCEPT, &value);
    }
    true
}

#[cfg(test)]
pub(super) mod tests;
