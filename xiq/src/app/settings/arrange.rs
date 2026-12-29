//! What is at the bar's sides, on the Bar page: a column for each side, its
//! parts in their order. One is dragged to where it is to be; a switch says
//! whether it is shown, and `Aa` whether its text is beside its icon.

use super::*;
use crate::bar::parts::{Part, Parts, Side};
use crate::ui::render::path::Icon;

const PART_H: u32 = 36;
const HEAD_H: u32 = 24;
/// Between the two columns.
const APART: u32 = 16;
const TEXT_W: u32 = 34;

/// A part that is being dragged: where the pointer is on the panel, and where
/// on its row it took hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    pub part: Part,
    at: (f64, f64),
    hold: (f64, f64),
    /// How many rows the longer column had: the page grows no shorter.
    rows: u32,
}

/// Where the columns are: their left ends and width, and the first row's top
/// on the unscrolled page.
#[derive(Clone, Copy)]
struct Columns {
    x: [u32; 2],
    w: u32,
    top: u32,
}

impl Columns {
    /// Below `above` px of the page.
    fn below(above: u32) -> Self {
        let w = (X1 - X0 - APART) / 2;
        Self { x: [X0, X0 + w + APART], w, top: above + ROW_H + HEAD_H }
    }

    /// The side and the row there that a point is on, `y` on the unscrolled
    /// page.
    fn at(self, x: f64, y: f64) -> (Side, usize) {
        let side = if x < (self.x[1] - APART / 2) as f64 { Side::Left } else { Side::Right };
        (side, ((y - self.top as f64) / PART_H as f64).max(0.0) as usize)
    }
}

/// The parts of a side that a bar of that style can show.
fn column(parts: &Parts, side: Side, style: u8) -> Vec<Part> {
    parts.on(side).map(|s| s.part).filter(|p| p.fits(style)).collect()
}

fn longest(parts: &Parts, style: u8) -> u32 {
    Side::BOTH.map(|side| column(parts, side, style).len()).into_iter().max().unwrap_or(0) as u32
}

/// The arrangement with `part` put into that row of that side.
fn moved(mut parts: Parts, part: Part, (side, row): (Side, usize), style: u8) -> Parts {
    let others: Vec<Part> = column(&parts, side, style).into_iter().filter(|p| *p != part).collect();
    parts.put(part, side, others.get(row).copied());
    parts
}

/// As it is while something is dragged about: as if that were let go there.
fn now(m: &Mon, carry: Option<&Carry>, scroll: u32, above: u32) -> Parts {
    let parts = m.bar.arranged();
    let Some(c) = carry else { return parts };
    let page_y = c.at.1 - (PAD + TITLE_H) as f64 + scroll as f64;
    // (By the middle of the row that is carried.)
    let (x, y) = (c.at.0 - c.hold.0 + Columns::below(above).w as f64 / 2.0, page_y - c.hold.1 + PART_H as f64 / 2.0);
    moved(parts, c.part, Columns::below(above).at(x, y), m.bar.style)
}

fn height(v: &View, m: &Mon) -> u32 {
    let rows = longest(&m.bar.arranged(), m.bar.style).max(v.carry.map_or(0, |c| c.rows));
    ROW_H + HEAD_H + rows * PART_H + 8
}

/// Draws it, `above` px down the page.
pub(super) fn layout(c: &mut Ctx, v: &View, m: &Mon, above: u32) {
    let y = c.y;
    c.label(y, "Parts", "drag one to where you want it; Aa shows its text too");
    c.also("arrange order icons battery volume network tray");
    if m.bar.parts.is_some() {
        c.button(c.x1 - 96, c.mid(y), 96, SEG_H, "As usual", Act::PartsUsual);
    }
    let columns = Columns::below(above);
    let shown = now(m, v.carry.as_ref(), c.scroll, above);
    let top = y + (ROW_H + HEAD_H) as i32;
    let names = if m.bar.at().vertical() { ["Upper end", "Lower end"] } else { ["Left side", "Right side"] };
    for (side, name) in Side::BOTH.into_iter().zip(names) {
        let x = columns.x[side as usize];
        if let Some(r) = c.vr(x + 8, y + ROW_I, columns.w - 8, HEAD_H) {
            c.text(r, &name.to_uppercase(), N::small_on(&[]), 11.0, 1.5, HAlign::Left);
        }
        for (row, part) in column(&shown, side, m.bar.style).into_iter().enumerate() {
            // (They make room for one that is dragged among them. By their
            // place on the page: scrolling moves them at once.)
            let to = [x as f32, (row as u32 * PART_H) as f32];
            let [px, py] = [0, 1].map(|axis| c.anim.get(KEY_PART | (part as u32) << 1 | axis as u32, to[axis]));
            if v.carry.is_some_and(|c| c.part == part) {
                if let Some(r) = c.vr(x, top + (row as u32 * PART_H) as i32 + 2, columns.w, PART_H - 4) {
                    c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::hover_tint()).radius(10.0), tag: None });
                }
            } else {
                part_row(c, v, m, part, (px.round() as u32, top + py.round() as i32), columns.w);
            }
        }
    }
    // The one that is dragged, over everything, where the pointer has it.
    if let Some(carry) = v.carry {
        let most = (W - columns.w) as f64;
        let at = ((carry.at.0 - carry.hold.0).clamp(0.0, most) as u32, (carry.at.1 - carry.hold.1) as i32);
        if let Some(r) = c.vr(at.0, at.1 + 1, columns.w, PART_H - 2) {
            c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::solid(N::menu_bg())).radius(10.0), tag: None });
            c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::sel_tint()).radius(10.0), tag: None });
        }
        part_row(c, v, m, carry.part, at, columns.w);
    }
    c.y += height(v, m) as i32;
}

fn part_row(c: &mut Ctx, v: &View, m: &Mon, part: Part, (x, y): (u32, i32), w: u32) {
    let slot = m.bar.arranged().of(part);
    let k = part as u8;
    let Some(r) = c.vr(x, y + 1, w, PART_H - 2) else { return };
    let (grab, carried) = (Act::PartMove(k).target(), v.carry.is_some_and(|c| c.part == part));
    if c.hover == Some(grab) && !carried {
        c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::hover_tint()).radius(10.0), tag: None });
    }
    if let Some(r) = c.vr(x + 8, y + (PART_H as i32 - 14) / 2, 14, 14) {
        c.items.push(Item::Icon { rect: r, icon: Icon::Grip, color: N::dim() });
    }
    let (switch, text) = (x + w - SWITCH_W - 8, x + w - SWITCH_W - TEXT_W - 16);
    c.switch(switch, y - (ROW_H - PART_H) as i32 / 2, slot.shown, Act::PartShown(k).target());
    if part.has_text() {
        let t = Act::PartText(k).target();
        if let Some(r) = c.vr(text, y + (PART_H as i32 - 24) / 2, TEXT_W, 24) {
            let on = c.anim.get(key_switch(t), slot.text as u8 as f32);
            let off = if c.hover == Some(t) { N::dot() } else { N::track() };
            c.items.push(Item::Pill { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32, color: mix(off, N::accent(), on) });
            c.text(r, "Aa", mix(N::dim_on(&[off]), N::on_accent(), on), 12.0, 0.0, HAlign::Center);
            let r = c.hr(r);
            c.hits.push(Hit { area: r, track: r, target: t });
        }
    }
    let missing = v.missing.contains(&part);
    let name = if missing { format!("{} (none here)", part.name()) } else { part.name().to_string() };
    if let Some(r) = c.vr(x + 32, y, text - x - 36, PART_H) {
        c.text(r, &name, if slot.shown && !missing { N::fg() } else { N::dim() }, 13.0, 0.0, HAlign::Left);
    }
    // (Behind its controls: the first target found wins.)
    let r = c.hr(r);
    c.hits.push(Hit { area: r, track: r, target: grab });
}

pub(super) fn press(app: &mut AppState, act: Act, name: &str) -> bool {
    let part = |k: u8| Part::ALL.get(k as usize).copied();
    let change = |app: &mut AppState, k: u8, how: fn(&mut crate::bar::parts::Slot)| {
        let Some(part) = part(k) else { return };
        let mut parts = app.bar_prefs.of(name).arranged();
        parts.change(part, how);
        keep(app, name, parts);
    };
    match act {
        Act::PartShown(k) => change(app, k, |s| s.shown = !s.shown),
        Act::PartText(k) => change(app, k, |s| s.text = !s.text),
        Act::PartsUsual => {
            app.bar_prefs.edit(name, |b| b.parts = None);
            app.redraw_all();
        }
        Act::PartMove(_) => {}
        _ => return false,
    }
    true
}

fn keep(app: &mut AppState, name: &str, parts: Parts) {
    app.bar_prefs.edit(name, |b| b.parts = (parts != Parts::usual(b.style)).then_some(parts));
    app.redraw_all();
}

/// `above` px of the page are over it.
pub(super) fn drag(app: &mut AppState, target: Target, phase: DragPhase, above: u32) -> bool {
    let Target::Setting(k, a, _) = target else { return false };
    let Some(part) = Part::ALL.get(a as usize).copied().filter(|_| k == Act::PartMove(0).code().0) else { return false };
    let Some(here) = app.settings else { return false };
    match phase {
        DragPhase::Start { x, y } => {
            let v = app.settings_view(here);
            let Some(m) = v.mons.get(v.sel) else { return false };
            let (columns, parts) = (Columns::below(above), m.bar.arranged());
            let side = parts.of(part).side;
            let row = column(&parts, side, m.bar.style).iter().position(|p| *p == part).unwrap_or(0) as u32;
            let top = (PAD + TITLE_H + columns.top + row * PART_H) as f64 - app.settings_scroll as f64;
            let hold = (x - columns.x[side as usize] as f64, y - top);
            app.settings_carry = Some(Carry { part, at: (x, y), hold, rows: longest(&parts, m.bar.style) });
        }
        DragPhase::Move { dx, dy } => {
            if let Some(c) = app.settings_carry.as_mut() {
                c.at = (c.at.0 + dx, c.at.1 + dy);
            }
        }
        DragPhase::End { dragged } => {
            let v = app.settings_view(here);
            let (carry, scroll) = (app.settings_carry.take(), app.settings_scroll);
            if let Some(m) = v.mons.get(v.sel).filter(|_| dragged) {
                keep(app, &m.name, now(m, carry.as_ref(), scroll, above));
            }
        }
    }
    true
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;
