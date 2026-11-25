//! Audio, two designs:
//! - List: output and input devices; the default output's highlight
//!   glides to the device you pick. Click to switch.
//! - Meter: a big level meter under the current output; click the device
//!   name to switch to the next output.

use super::*;

const HEAD_H: u32 = 20;
const ROW_H: u32 = 28;

const BIG_SEGS: u32 = 28;
/// The design with the live level meter (the only one that needs audio
/// capture).
pub const METER: u8 = 1;

pub fn size(style: u8, ctx: &Ctx) -> (u32, u32) {
    if style == 1 {
        return (300, PAD + HEAD_H + 4 + 22 + 10 + 22 + PAD);
    }
    let n_out = ctx.snap.sinks.len().max(1) as u32;
    let n_in = ctx.snap.sources.len() as u32;
    let inputs = if n_in > 0 { 10 + HEAD_H + 4 + n_in * ROW_H } else { 0 };
    (300, PAD + HEAD_H + 4 + n_out * ROW_H + inputs + PAD - 4)
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    let mut y = PAD;
    if style == 1 {
        b.label(x, y, HEAD_H, "output");
        y += HEAD_H + 4;
        let sinks = &ctx.snap.sinks;
        let cur = sinks.iter().position(|d| d.name == ctx.snap.sink);
        let label = cur.map_or("no output", |i| sinks[i].label.as_str());
        let r = Rect::new(x - 8, y, w + 16, 22);
        if !sinks.is_empty() {
            // Click: the next output.
            let next = cur.map_or(0, |i| (i + 1) % sinks.len());
            let t = Target::SysSink(next as u8);
            if b.hovered(t) {
                b.rect(r, N::hover_tint(), 8.0);
            }
            b.hit(r, t);
        }
        b.text(Rect::new(x, y, w, 22), label, N::fg(), 13.0, Family::Sans, 0.0, HAlign::Left);
        y += 22 + 10;
        // Tall segments that rise with the level, brighter toward the top.
        let seg_w = (w - (BIG_SEGS - 1) * 3) / BIG_SEGS;
        let lit = ctx.live.level.clamp(0.0, 1.0) * BIG_SEGS as f32;
        for k in 0..BIG_SEGS {
            let on = (lit - k as f32).clamp(0.0, 1.0);
            let c = mix(N::track(), N::fg(), on * (0.55 + 0.45 * k as f32 / BIG_SEGS as f32));
            b.rect(Rect::new(x + k * (seg_w + 3), y, seg_w, 22), c, 2.0);
        }
        return b.done();
    }
    b.label(x, y, HEAD_H, "output");
    y += HEAD_H + 4;
    let rows_y = y;
    if ctx.snap.sinks.is_empty() {
        b.text(Rect::new(x, y, w, ROW_H), "no outputs", N::dim(), 13.0, Family::Sans, 0.0, HAlign::Left);
        y += ROW_H;
    } else {
        // The default device's highlight, gliding between rows.
        let hy = rows_y as f32 + ctx.live.audio_sel * ROW_H as f32;
        b.rect(Rect::new(x - 8, hy.round() as u32, w + 16, ROW_H), N::sel_tint(), 8.0);
        for (i, d) in ctx.snap.sinks.iter().enumerate() {
            y = device_row(&mut b, y, &d.label, d.name == ctx.snap.sink, Target::SysSink(i as u8));
        }
    }
    if !ctx.snap.sources.is_empty() {
        y += 10;
        b.label(x, y, HEAD_H, "input");
        y += HEAD_H + 4;
        for (i, d) in ctx.snap.sources.iter().enumerate() {
            let sel = d.name == ctx.snap.source;
            if sel {
                b.rect(Rect::new(x - 8, y, w + 16, ROW_H), N::sel_tint(), 8.0);
            }
            y = device_row(&mut b, y, &d.label, sel, Target::SysSource(i as u8));
        }
    }
    b.done()
}

fn device_row(b: &mut B, y: u32, label: &str, sel: bool, t: Target) -> u32 {
    let (x, w) = (b.x, b.w);
    let r = Rect::new(x - 8, y, w + 16, ROW_H);
    if b.hovered(t) {
        b.rect(r, N::hover_tint(), 8.0);
    }
    b.circle((x + 3) as f32, (y + ROW_H / 2) as f32, 2.5, if sel { N::accent() } else { N::dot() });
    let c = if sel { N::fg() } else { N::dim() };
    b.text(Rect::new(x + 16, y, w - 16, ROW_H), label, c, 13.0, Family::Sans, 0.0, HAlign::Left);
    b.hit(r, t);
    y + ROW_H
}
