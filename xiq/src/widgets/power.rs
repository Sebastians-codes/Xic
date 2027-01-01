//! Power, three designs (click a profile to switch):
//! - Graph: the profile picker as a segmented control whose highlight
//!   slides to the chosen profile, and a live graph of the CPU clock.
//! - Compact: just the segmented control.
//! - Gauge: the CPU clock as a dial beside a vertical profile picker.

use super::*;
use crate::bar::syspanel::PROFILES;

const HEAD_H: u32 = 18;
const SEG_H: u32 = 28;
const GRAPH_H: u32 = 34;
const GAUGE_R: f32 = 38.0;

pub fn size(style: u8) -> (u32, u32) {
    match style {
        1 => (280, PAD + SEG_H + PAD),
        2 => (280, PAD + 3 * SEG_H + 8 + PAD),
        _ => (280, PAD + HEAD_H + 6 + SEG_H + 14 + HEAD_H + 4 + GRAPH_H + PAD),
    }
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    let mut y = PAD;
    let labels: Vec<&str> = PROFILES.iter().map(|(_, l)| *l).collect();
    let targets: Vec<Target> = (0..PROFILES.len() as u8).map(Target::SysProfile).collect();
    let active = !ctx.snap.profile.is_empty();
    let s = ctx.series;
    match style {
        1 => segmented(&mut b, Rect::new(x, y, w, SEG_H), &labels, ctx.live.power_sel, active, &targets),
        2 => {
            // Gauge: clock / max as a dial on the left.
            let (cx, cy) = ((x as f32) + GAUGE_R + 4.0, y as f32 + (3 * SEG_H + 8) as f32 / 2.0);
            let start = -0.75 * std::f32::consts::PI;
            let sweep = 1.5 * std::f32::consts::PI;
            let frac = s.freq.last() / s.freq_max.max(s.freq.max()).max(0.1);
            b.out.push(Item::Arc { cx, cy, r: GAUGE_R, width: 6.0, start, sweep, color: N::track() });
            b.out.push(Item::Arc { cx, cy, r: GAUGE_R, width: 6.0, start, sweep: sweep * frac.clamp(0.02, 1.0), color: N::level() });
            let d = 2 * GAUGE_R as u32;
            b.text(Rect::new((cx - GAUGE_R) as u32, (cy - 14.0) as u32, d, 20), &format!("{:.2}", s.freq.last()), N::fg(), 14.0, Family::Mono, 0.0, HAlign::Center);
            b.text(Rect::new((cx - GAUGE_R) as u32, (cy + 4.0) as u32, d, 16), "GHZ", N::dim(), 11.0, Family::Sans, 1.5, HAlign::Center);
            // Vertical picker with a sliding highlight.
            let px = x + d + 24;
            let pw = w - (px - x);
            let track = Rect::new(px, y, pw, 3 * SEG_H + 8);
            b.rect(track, N::track(), 14.0);
            if active {
                let hy = y as f32 + 4.0 + ctx.live.power_sel * SEG_H as f32;
                b.out.push(Item::Pill { x: px as f32 + 4.0, y: hy, w: pw as f32 - 8.0, h: SEG_H as f32, color: N::accent() });
            }
            for (i, label) in labels.iter().enumerate() {
                let r = Rect::new(px, y + 4 + i as u32 * SEG_H, pw, SEG_H);
                let under = (1.0 - (ctx.live.power_sel - i as f32).abs()).clamp(0.0, 1.0);
                let base = if b.hovered(targets[i]) { N::fg() } else { mix(N::dim(), N::fg(), 0.6) };
                let c = if active { mix(base, N::on_accent(), under) } else { N::dim() };
                b.text(r, &label.to_uppercase(), c, 12.0, Family::Sans, 1.2, HAlign::Center);
                b.hit(r, targets[i]);
            }
        }
        _ => {
            b.label(x, y, HEAD_H, "power");
            y += HEAD_H + 6;
            segmented(&mut b, Rect::new(x, y, w, SEG_H), &labels, ctx.live.power_sel, active, &targets);
            y += SEG_H + 14;
            b.label(x, y, HEAD_H, "cpu clock");
            b.text(Rect::new(x + w - 90, y, 90, HEAD_H), &format!("{:.2} GHz", s.freq.last()), N::fg(), 12.0, Family::Mono, 0.0, HAlign::Right);
            y += HEAD_H + 4;
            b.rect(Rect::new(x, y + GRAPH_H - 1, w, 1), N::track(), 0.0);
            b.graph(Rect::new(x, y, w, GRAPH_H), s.freq.scaled(s.freq_max.max(s.freq.max())), ctx.live.scroll, N::level());
        }
    }
    b.done()
}
