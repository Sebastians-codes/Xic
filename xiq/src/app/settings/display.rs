//! The Display page: xiq's own UI scale on this monitor ("Size") and the
//! background look. niri's output scale is a different thing — it lives on
//! the Monitors page.

use super::*;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn measure(_v: &View, _m: &Mon) -> u32 {
    2 * ROW_H
}

fn layout(c: &mut Ctx, _v: &View, m: &Mon) {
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
        _ => return false,
    }
    true
}
