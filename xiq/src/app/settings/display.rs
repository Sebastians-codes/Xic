//! The Display page: xiq's own UI scale on this monitor ("Size") and the
//! background look, and the night light. niri's output scale is a different
//! thing — it lives on the Monitors page.

use super::*;
use crate::services::nightlight::clock;

/// The warmth slider's track.
const TRACK_W: u32 = 220;
const TRACK_X: u32 = W - PAD - TRACK_W;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag, capture: super::no_capture };

/// The schedule and what a monitor has are xic's: wlsunset is on, or not.
fn measure(v: &View, _m: &Mon) -> u32 {
    if v.xic.is_some() { 6 * ROW_H } else { 4 * ROW_H }
}

fn layout(c: &mut Ctx, v: &View, m: &Mon) {
    let scale_labels: Vec<String> = STEPS.iter().map(|s| format!("{}%", (s * 100.0).round())).collect();
    let cell = 52;
    let y = c.y;
    c.label(y, "Size", "xiq on this monitor");
    let on = STEPS.iter().position(|s| (s - m.scale).abs() < 0.01);
    c.seg(c.x1 - cell * STEPS.len() as u32, c.mid(y), cell, &scale_labels, on, &|s| Act::Scale(s as u8));
    c.y += ROW_I;
    let looks: Vec<String> = crate::app::widget::LOOKS.iter().map(|s| s.to_string()).collect();
    let lcell = 84;
    // (Everything of xiq's except the applets, which have their own looks.)
    let y = c.y;
    c.label(y, "Background", "bar, dock, launcher, notifications, menus");
    c.seg(c.x1 - lcell * looks.len() as u32, c.mid(y), lcell, &looks, Some(m.look as usize), &|l| Act::BarLook(l as u8));
    c.y += ROW_I;
    night(c, v, m);
}

fn night(c: &mut Ctx, v: &View, m: &Mon) {
    let n = &v.night;
    let y = c.y;
    c.label(y, "Night light", "warmer colours");
    c.switch(c.x1 - 46, y, n.enabled, Act::Night.target());
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Warmth", &format!("{} K", n.temp));
    warmth(c, y, n.temp, n.enabled);
    c.y += ROW_I;
    if v.xic.is_none() {
        return;
    }
    let y = c.y;
    c.label(y, "Night hours", if n.timed { "warm between these" } else { "warm all day" });
    c.switch(c.x1 - 46, y, n.timed, Act::NightHours(0, 0).target());
    if n.timed {
        for (k, at, x) in [(1, n.hours.0, c.x1 - 310), (2, n.hours.1, c.x1 - 178)] {
            c.button(x, c.mid(y), 28, SEG_H, "\u{2212}", Act::NightHours(k, 0));
            if let Some(r) = c.vr(x + 30, c.mid(y), 52, SEG_H) {
                c.text(r, &clock(at), N::fg(), 13.0, 0.0, HAlign::Center);
            }
            c.button(x + 84, c.mid(y), 28, SEG_H, "+", Act::NightHours(k, 1));
        }
    }
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Night light here", "on this monitor");
    c.switch(c.x1 - 46, y, !n.except.contains(&m.name), Act::NightHere.target());
    c.y += ROW_I;
}

/// Warmest at the left, as in the system panel.
fn warmth(c: &mut Ctx, y: i32, temp: u32, on: bool) {
    let mid = y + ROW_I / 2;
    let frac = (temp - N::NIGHT_MIN) as f32 / (N::NIGHT_MAX - N::NIGHT_MIN) as f32;
    let fill = (TRACK_W as f32 * frac).round() as u32;
    let col = if on { N::accent() } else { N::dim() };
    let mut bar = |x, top, w, h: u32, col| {
        if let Some(rect) = c.vr(x, top, w, h) {
            c.items.push(Item::Panel { rect, style: Style::default().bg(col).radius((h / 2) as f32), tag: None });
        }
    };
    bar(TRACK_X, mid - 3, TRACK_W, 6, N::track());
    bar(TRACK_X, mid - 3, fill.max(1), 6, col);
    bar((TRACK_X + fill).saturating_sub(6).min(TRACK_X + TRACK_W - 12), mid - 6, 12, 12, col);
    if let Some(r) = c.vr(TRACK_X, c.mid(y), TRACK_W, SEG_H) {
        let r = c.hr(r);
        c.hits.push(Hit { area: r, track: r, target: Act::NightWarmth.target() });
    }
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

fn press(app: &mut AppState, act: Act, i: usize, name: &str) -> bool {
    match act {
        Act::Scale(s) => {
            if let Some(&v) = STEPS.get(s as usize) {
                app.set_ui_scale(i, v);
            }
        }
        Act::BarLook(l) => {
            app.bar_prefs.edit(&name, |b| b.look = Some(l));
            app.redraw_all();
        }
        Act::Night => app.toggle_night(),
        Act::NightHours(0, _) => app.change_night(|n| n.toggle_timed()),
        Act::NightHours(k, later) => app.change_night(|n| n.step_hours(k == 2, later != 0)),
        Act::NightHere => app.change_night(|n| n.toggle_monitor(name)),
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
                Target::Setting(k @ 26..=29, a, b) => Some((k, a, b)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_hours_and_the_switch_per_monitor_show_only_on_xic() {
        let plain = View { page: PAGE_DISPLAY, ..view(1) };
        assert_eq!(kinds(&plain), [(26, 0, 0), (27, 0, 0)]);
        let mut v = View { xic: Some(Vec::new()), night: Kept::default(), ..plain };
        assert_eq!(kinds(&v), [(26, 0, 0), (27, 0, 0), (28, 0, 0), (29, 0, 0)]);
        v.night = Kept { timed: true, ..Kept::default() };
        let steps = kinds(&v).iter().filter(|(k, a, _)| *k == 28 && *a > 0).count();
        assert_eq!(steps, 4, "each end earlier and later");
        let f = super::super::tests::fonts();
        for hit in super::super::layout(&v, None, &f, &SetAnim::default(), 0).hits {
            assert!(hit.area.right() <= W - PAD && hit.area.bottom() <= super::super::height(&v) - PAD + 1);
        }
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
