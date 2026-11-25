//! Bluetooth, two designs (power toggle in both; click a device to
//! connect / disconnect):
//! - List: paired devices (connected first), each with a battery arc that
//!   sweeps up when it connects and back down when it drops.
//! - Rings: the devices side by side as battery rings, names below.

use super::*;

const HEAD_H: u32 = 20;
const ROW_H: u32 = 40;

fn rows(ctx: &Ctx) -> usize {
    if ctx.snap.bt_on == Some(true) { ctx.snap.bt.len().max(1) } else { 1 }
}

const RING_CELL: u32 = 72;

/// Nothing to list (off, no adapter, nothing paired): a one-line card.
fn empty(ctx: &Ctx) -> bool {
    ctx.snap.bt_on != Some(true) || ctx.snap.bt.is_empty()
}

const MSG_H: u32 = 22;

pub fn size(style: u8, ctx: &Ctx) -> (u32, u32) {
    if empty(ctx) {
        return (if style == 1 { 220 } else { 280 }, PAD + HEAD_H + 6 + MSG_H + PAD);
    }
    match style {
        1 => {
            let n = rows(ctx) as u32;
            ((2 * PAD + n * RING_CELL).max(220), PAD + HEAD_H + 8 + 52 + 18 + PAD)
        }
        _ => (280, PAD + HEAD_H + 6 + rows(ctx) as u32 * ROW_H + PAD - 4),
    }
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    let mut y = PAD;
    b.label(x, y, HEAD_H, "bluetooth");
    match ctx.snap.bt_on {
        // The power toggle (the bar's on/off pill).
        Some(on) => toggle(&mut b, x + w - 22, y, HEAD_H, on, Target::SysBt),
        None => b.text(Rect::new(x + w - 100, y, 100, HEAD_H), "no adapter", N::dim(), 12.0, Family::Mono, 0.0, HAlign::Right),
    }
    y += HEAD_H + 6;
    if ctx.snap.bt_on != Some(true) || ctx.snap.bt.is_empty() {
        let msg = if ctx.snap.bt_on == Some(true) { "no paired devices" } else { "bluetooth is off" };
        b.text(Rect::new(x, y, w, MSG_H), msg, N::dim(), 13.0, Family::Sans, 0.0, HAlign::Left);
        return b.done();
    }
    if style == 1 {
        let cell = w / ctx.snap.bt.len() as u32;
        for (i, d) in ctx.snap.bt.iter().enumerate() {
            let t = Target::SysBtDev(i as u8);
            let r = Rect::new(x + cell * i as u32, y, cell, 52 + 18);
            if b.hovered(t) {
                b.rect(r, N::hover_tint(), 10.0);
            }
            let frac = ctx.live.bt.iter().find(|(m, _)| *m == d.mac).map_or(0.0, |(_, f)| *f);
            let (cx, cy) = ((r.x + cell / 2) as f32, (y + 26) as f32);
            b.ring(cx, cy, 20.0, 4.0, frac, if d.connected { N::accent() } else { N::dim() });
            let v = d.battery.filter(|_| d.connected).map(|p| format!("{p}%")).unwrap_or_else(|| "\u{2013}".into());
            b.text(Rect::new(r.x, (cy - 9.0) as u32, cell, 18), &v, N::fg(), 11.0, Family::Mono, 0.0, HAlign::Center);
            let nc = if d.connected { N::fg() } else { N::dim() };
            b.text(Rect::new(r.x + 2, y + 52, cell - 4, 18), &d.name, nc, 11.0, Family::Sans, 0.0, HAlign::Center);
            b.hit(r, t);
        }
        return b.done();
    }
    for (i, d) in ctx.snap.bt.iter().enumerate() {
        let t = Target::SysBtDev(i as u8);
        let r = Rect::new(x - 8, y + 2, w + 16, ROW_H - 4);
        if b.hovered(t) {
            b.rect(r, N::hover_tint(), 10.0);
        }
        let frac = ctx.live.bt.iter().find(|(m, _)| *m == d.mac).map_or(0.0, |(_, f)| *f);
        let (cx, cy) = ((x + 14) as f32, (y + ROW_H / 2) as f32);
        b.ring(cx, cy, 11.0, 3.0, frac, if d.connected { N::accent() } else { N::dim() });
        let nc = if d.connected { N::fg() } else { N::dim() };
        b.text(Rect::new(x + 36, y + 4, w - 36 - 60, 18), &d.name, nc, 13.0, Family::Sans, 0.0, HAlign::Left);
        let sub = if d.connected { "connected" } else { "paired" };
        b.text(Rect::new(x + 36, y + 20, w - 36 - 60, 16), sub, N::dim(), 11.0, Family::Sans, 0.0, HAlign::Left);
        if let Some(p) = d.battery.filter(|_| d.connected) {
            b.text(Rect::new(x + w - 60, y, 60, ROW_H), &format!("{p}%"), N::fg(), 12.0, Family::Mono, 0.0, HAlign::Right);
        }
        b.hit(r, t);
        y += ROW_H;
    }
    b.done()
}
