//! The niri pages, until each lands: Monitors (T3), Keybinds (T4),
//! Autostart and Input (T5), Effects and Layout (T6). Each becomes its own
//! module behind the same seam (`PageMod`); the shared placeholder draws a
//! one-line description and which task brings it.

use super::*;

/// One placeholder serves all six: the page index picks its text.
pub(super) const PAGE: PageMod = PageMod { measure, layout, press: super::no_press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn measure(_v: &View, _m: &Mon) -> u32 {
    2 * ROW_H
}

/// What the page will do, and the task that brings it.
fn blurb(page: u8) -> (&'static str, &'static str) {
    match page {
        PAGE_MONITORS => ("Arrange monitors by drag, with snapping; mode, scale, transform.", "T3"),
        PAGE_KEYBINDS => ("View, add, edit and delete keybinds; record combos live.", "T4"),
        PAGE_AUTOSTART => ("Programs that start with the session, on or off.", "T5"),
        PAGE_INPUT => ("Mouse, touchpad and keyboard; cursor and focus.", "T5"),
        PAGE_EFFECTS => ("Blur, window opacity and corner radius.", "T6"),
        PAGE_LAYOUT => ("Gaps and column widths.", "T6"),
        _ => ("", ""),
    }
}

fn layout(c: &mut Ctx, _v: &View, _m: &Mon) {
    let (what, task) = blurb(c.page);
    let y = c.y;
    if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
        c.text(r, what, N::dim(), 12.0, 0.0, HAlign::Left);
    }
    c.y += ROW_I;
    let y = c.y;
    c.label(y, &format!("Coming with {task}."), "");
    c.y += ROW_I;
}
