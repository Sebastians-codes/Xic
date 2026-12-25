//! The Night light page: whether the colours are warm, how warm, and on xic
//! also when and on which monitors.

use super::*;
use crate::services::nightlight::clock;

/// The warmth slider's track.
const TRACK_W: u32 = 260;
const TRACK_X: u32 = X1 - TRACK_W;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag, capture: super::no_capture };

/// (The hours and what a monitor has are xic's: wlsunset is on, or not.)
fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let n = &v.night;
    c.group("Night light");
    c.toggle("Warmer colours", "easier on the eyes in the evening", n.enabled, Act::Night);
    let y = c.y;
    c.label(y, "Warmth", &format!("{} K, warmest at the left", n.temp));
    c.also("temperature kelvin");
    // Warmest at the left, as in the system panel.
    let part = (n.temp - N::NIGHT_MIN) as f32 / (N::NIGHT_MAX - N::NIGHT_MIN) as f32;
    c.slider((TRACK_X, TRACK_W), y, part, n.enabled, Act::NightWarmth.target());
    c.y += ROW_I;
    if v.xic.is_none() {
        return;
    }
    c.group("When");
    c.toggle("Only at night", if n.timed { "between these hours" } else { "off: all day long" }, n.timed, Act::NightHours(0, 0));
    c.also("schedule hours time automatic");
    if n.timed {
        for (k, name, at) in [(1, "From", n.hours.0), (2, "Until", n.hours.1)] {
            let y = c.y;
            c.label(y, name, "");
            c.also("night light hours time");
            let x = c.x1 - 130;
            c.button(x, c.mid(y), 32, SEG_H, "\u{2212}", Act::NightHours(k, 0));
            if let Some(r) = c.vr(x + 34, c.mid(y), 62, SEG_H) {
                c.text(r, &clock(at), N::fg(), 14.0, 0.0, HAlign::Center);
            }
            c.button(x + 98, c.mid(y), 32, SEG_H, "+", Act::NightHours(k, 1));
            c.y += ROW_I;
        }
    }
    c.group("Where");
    if v.mons.len() > 1 {
        for (k, m) in v.mons.iter().enumerate() {
            c.toggle(&m.called, "", !n.except.contains(&m.name), Act::NightHere(k as u8));
            c.also("night light screen monitor");
        }
    }
    c.toggle("Films and games too", "off: what fills the screen has its own colours", n.fullscreen, Act::NightFull);
    c.also("night light fullscreen");
}

/// The slider follows the pointer, wherever it goes.
fn drag(app: &mut AppState, target: Target, phase: DragPhase) -> bool {
    if target != Act::NightWarmth.target() {
        return false;
    }
    let x = match phase {
        DragPhase::Start { x, .. } => Some(x),
        DragPhase::Move { .. } => app.settings_drag.map(|d| d.last.0),
        DragPhase::End { .. } => None,
    };
    if let Some(x) = x {
        let track = Rect::new(TRACK_X, 0, TRACK_W, SEG_H);
        app.set_night_temp(crate::bar::syspanel::slider_temp(track, x));
    }
    true
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    match act {
        Act::Night => app.toggle_night(),
        Act::NightHours(0, _) => app.change_night(|n| n.toggle_timed()),
        Act::NightHours(k, later) => app.change_night(|n| n.step_hours(k == 2, later != 0)),
        Act::NightHere(k) => {
            let Some(name) = app.settings_out(k).map(|i| app.outs[i].name.clone()) else { return true };
            app.change_night(|n| n.toggle_monitor(&name));
        }
        Act::NightFull => app.change_night(|n| n.toggle_fullscreen()),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::tests::{one_monitor, view};
    use super::*;
    use crate::services::nightlight::{Kept, NightLight};

    fn kinds(v: &View) -> Vec<(u8, u8, u8)> {
        let d = super::super::layout(v, None, &super::super::tests::fonts(), &SetAnim::default(), 0);
        d.hits
            .iter()
            .filter_map(|h| match h.target {
                Target::Setting(k @ (26..=29 | 118), a, b) => Some((k, a, b)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_hours_and_the_switch_per_monitor_show_only_on_xic() {
        let plain = View { page: PAGE_NIGHT, ..view(2) };
        assert_eq!(kinds(&plain), [(26, 0, 0), (27, 0, 0)]);
        let mut v = View { xic: Some(Vec::new()), night: Kept::default(), ..plain };
        assert_eq!(kinds(&v), [(26, 0, 0), (27, 0, 0), (28, 0, 0), (29, 0, 0), (29, 1, 0), (118, 0, 0)]);
        v.night = Kept { timed: true, ..Kept::default() };
        let steps = kinds(&v).iter().filter(|(k, a, _)| *k == 28 && *a > 0).count();
        assert_eq!(steps, 4, "each end earlier and later");
        v.mons.truncate(1);
        assert!(kinds(&v).iter().all(|(k, ..)| *k != 29), "nothing to choose between");
    }

    #[test]
    fn the_warmth_follows_the_pointer_from_end_to_end() {
        let mut app = one_monitor();
        app.night = Some(NightLight::fixed(false, 4500));
        let target = Act::NightWarmth.target();
        let mut at = |x: u32| {
            assert!(drag(&mut app, target, DragPhase::Start { x: x as f64, y: 0.0 }));
            let n = app.night.as_ref().unwrap();
            (n.enabled, n.temp)
        };
        assert_eq!(at(TRACK_X), (true, N::NIGHT_MIN));
        assert_eq!(at(TRACK_X + TRACK_W + 40), (true, N::NIGHT_MAX));
        assert_eq!(at(TRACK_X + TRACK_W / 2).1, (N::NIGHT_MIN + N::NIGHT_MAX) / 2);
        assert!(!drag(&mut app, Act::Night.target(), DragPhase::Start { x: 0.0, y: 0.0 }));
    }
}
