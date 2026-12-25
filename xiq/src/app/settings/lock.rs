//! The Lock & sleep page: when the session locks and the screens go off.

use super::*;
use crate::app::idle::{IdlePrefs, LOCK_CHOICES, OFF_CHOICES};

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    c.group("When nobody is there");
    let after = |m: u32, plus: &str| if m == 0 { "Never".to_string() } else { format!("{plus}{m} min") };
    let labels = LOCK_CHOICES.map(|m| after(m, ""));
    let on = LOCK_CHOICES.iter().position(|m| *m == v.idle.lock_min);
    c.choose("Lock after", "and always before it sleeps", &labels.each_ref().map(String::as_str), on, &|k| Act::LockAfter(k as u8));
    c.also("screen saver idle password");
    // (xiq cannot turn xic's screens off: the row isn't offered there.)
    if v.xic.is_none() {
        let labels = OFF_CHOICES.map(|m| after(m, "+"));
        let on = OFF_CHOICES.iter().position(|m| *m == v.idle.off_min);
        let why = if v.idle.lock_min == 0 { "only while it locks by itself" } else { "so long after it has locked" };
        c.choose("Screens off", why, &labels.each_ref().map(String::as_str), on, &|k| Act::ScreensOff(k as u8));
        c.also("power blank dark");
    }
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    match act {
        Act::LockAfter(k) => {
            let m = LOCK_CHOICES.get(k as usize).copied().unwrap_or(5);
            app.set_idle_prefs(IdlePrefs { lock_min: m, ..app.idle_prefs });
        }
        Act::ScreensOff(k) => {
            let m = OFF_CHOICES.get(k as usize).copied().unwrap_or(1);
            app.set_idle_prefs(IdlePrefs { off_min: m, ..app.idle_prefs });
        }
        _ => return false,
    }
    true
}
