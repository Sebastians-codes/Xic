//! The Lock & idle page: when the session locks and the screens go off.

use super::*;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn measure(v: &View, _m: &Mon) -> u32 {
    if screens_off_works(v) { 2 * ROW_H } else { ROW_H }
}

/// xiq cannot turn xic's screens off, so the row isn't offered there.
fn screens_off_works(v: &View) -> bool {
    v.xic.is_none()
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let mins = |m: &u32, never: &str| if *m == 0 { never.to_string() } else { format!("{m} min") };
    let lock_labels: Vec<String> = crate::app::idle::LOCK_CHOICES.iter().map(|m| mins(m, "Never")).collect();
    let on = crate::app::idle::LOCK_CHOICES.iter().position(|m| *m == v.idle.lock_min);
    let y = c.y;
    c.label(y, "Lock after", "idle this long (it also locks before suspend)");
    c.seg(c.x1 - 62 * 6, c.mid(y), 62, &lock_labels, on, &|k| Act::LockAfter(k as u8));
    c.y += ROW_I;
    if !screens_off_works(v) {
        return;
    }
    let off_labels: Vec<String> = crate::app::idle::OFF_CHOICES.iter().map(|m| if *m == 0 { "Never".to_string() } else { format!("+{m} min") }).collect();
    let on = crate::app::idle::OFF_CHOICES.iter().position(|m| *m == v.idle.off_min);
    let y = c.y;
    let why = if v.idle.lock_min == 0 { "off while it never locks" } else { "screens off this long after the lock" };
    c.label(y, "Screens off", why);
    c.seg(c.x1 - 72 * 4, c.mid(y), 72, &off_labels, on, &|k| Act::ScreensOff(k as u8));
    c.y += ROW_I;
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    match act {
        Act::LockAfter(k) => {
            let m = crate::app::idle::LOCK_CHOICES.get(k as usize).copied().unwrap_or(5);
            app.set_idle_prefs(crate::app::idle::IdlePrefs { lock_min: m, ..app.idle_prefs });
        }
        Act::ScreensOff(k) => {
            let m = crate::app::idle::OFF_CHOICES.get(k as usize).copied().unwrap_or(1);
            app.set_idle_prefs(crate::app::idle::IdlePrefs { off_min: m, ..app.idle_prefs });
        }
        _ => return false,
    }
    true
}
