//! Stats, three designs:
//! - Graphs: CPU and RAM as live graphs that scroll in each sample, disk
//!   and battery as rings (the battery ring breathes while charging).
//! - Rings: CPU, RAM, disk and battery as four dials.
//! - Bars: the sys panel's rows — label, bar, value.

use super::*;

const LABEL_H: u32 = 18;
const GRAPH_H: u32 = 34;
const RING_R: f32 = 22.0;
const RING_W: f32 = 5.0;
const BAR_ROW: u32 = 24;
/// Rings design: centre-to-centre spacing.
const RING_CELL: u32 = 64;

/// The colour each has in all designs, and in the machine's popup: these stand
/// together, and are told apart by it where there are several accents. The
/// battery has the text's then.
pub fn color(name: &str) -> [u8; 4] {
    let [cpu, ram, disk] = N::accents::accents();
    match name {
        "cpu" => cpu,
        "ram" => ram,
        "disk" => disk,
        _ if N::accents::several() => N::fg(),
        _ => cpu,
    }
}

/// (label, fraction, text, charging) for each stat a design shows.
fn values(ctx: &Ctx, with_graphs: bool) -> Vec<(&'static str, f32, String, bool)> {
    let s = ctx.stats;
    let mut v = Vec::new();
    if !with_graphs {
        // The graphs' sampler when it runs, else the panel's.
        let cpu = if ctx.series.cpu.len() > 0 { ctx.series.cpu.last() } else { s.cpu };
        v.push(("cpu", cpu, String::new(), false));
        v.push(("ram", s.ram, String::new(), false));
    }
    v.push(("disk", s.disk, String::new(), false));
    if let Some((bat, charging)) = s.battery {
        v.push(("bat", bat, String::new(), charging));
    }
    for e in &mut v {
        // The number is the sample; the ring glides to it.
        e.2 = format!("{}{}", if e.3 { "+" } else { "" }, pct(e.1));
        let k = match e.0 {
            "cpu" => 0,
            "ram" => 1,
            "disk" => 2,
            _ => 3,
        };
        if let Some(r) = ctx.live.rings {
            e.1 = r[k];
        }
    }
    v
}

pub fn size(style: u8, ctx: &Ctx) -> (u32, u32) {
    match style {
        1 => {
            // Ring edges sit exactly PAD in from the sides.
            let n = values(ctx, false).len() as u32;
            let ring = 2 * RING_R as u32 + RING_W as u32;
            (2 * PAD + (n - 1) * RING_CELL + ring, PAD + ring + 12 + PAD)
        }
        2 => {
            let rows = values(ctx, false).len() as u32;
            (280, PAD + rows * BAR_ROW + (rows - 1) * 8 + PAD)
        }
        _ => {
            let graphs = 2 * (LABEL_H + 4 + GRAPH_H + 14) + 6;
            let rings = 2 * RING_R as u32 + 24; // ring + its label
            (300, PAD + graphs + rings + PAD)
        }
    }
}

/// A row of rings with values inside and labels below, from `y`.
fn rings(b: &mut B, ctx: &Ctx, y: u32, list: Vec<(&str, f32, String, bool)>) {
    let (x, w) = (b.x, b.w);
    let cell = w / list.len().max(1) as u32;
    for (i, (name, frac, value, charging)) in list.into_iter().enumerate() {
        let cx = (x + cell * i as u32 + cell / 2) as f32;
        let cy = y as f32 + RING_R + 2.0;
        if charging && ctx.live.pulse > 0.0 {
            // A soft halo that swells and fades once per pulse.
            let p = ctx.live.pulse;
            let a = (p * std::f32::consts::PI).sin();
            b.out.push(Item::Arc {
                cx,
                cy,
                r: RING_R + 2.0 + 4.0 * p,
                width: 2.0,
                start: 0.0,
                sweep: std::f32::consts::TAU,
                color: with_alpha(color(name), 0.35 * a),
            });
        }
        b.ring(cx, cy, RING_R, RING_W, frac, color(name));
        let vr = Rect::new((cx - RING_R) as u32, (cy - 9.0) as u32, 2 * RING_R as u32, 18);
        b.text(vr, &value, N::fg(), 11.0, Family::Mono, 0.0, HAlign::Center);
        let lr = Rect::new((cx - 40.0) as u32, (cy + RING_R + 6.0) as u32, 80, 16);
        b.text(lr, &name.to_uppercase(), N::dim(), 11.0, Family::Sans, 1.5, HAlign::Center);
    }
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    match style {
        1 => {
            // Packed rings: edges PAD from every side, labels just below.
            let list = values(ctx, false);
            let half = RING_R + RING_W / 2.0;
            for (i, (name, frac, value, _)) in list.into_iter().enumerate() {
                let cx = x as f32 + half + (i as u32 * RING_CELL) as f32;
                let cy = PAD as f32 + half;
                b.ring(cx, cy, RING_R, RING_W, frac, color(name));
                let vr = Rect::new((cx - RING_R) as u32, (cy - 9.0) as u32, 2 * RING_R as u32, 18);
                b.text(vr, &value, N::fg(), 11.0, Family::Mono, 0.0, HAlign::Center);
                let lr = Rect::new((cx - 30.0) as u32, (cy + half) as u32, 60, 16);
                b.text(lr, &name.to_uppercase(), N::dim(), 10.0, Family::Sans, 1.5, HAlign::Center);
            }
        }
        2 => {
            let mut y = PAD;
            for (name, frac, value, _) in values(ctx, false) {
                b.label(x, y, BAR_ROW, name);
                let tw = w - 46 - 8 - 50;
                b.rect(Rect::new(x + 46, y + 9, tw, 6), N::track(), 3.0);
                let fill = (tw as f32 * frac.clamp(0.0, 1.0)).round() as u32;
                if fill > 0 {
                    b.rect(Rect::new(x + 46, y + 9, fill, 6), color(name), 3.0);
                }
                b.text(Rect::new(x + w - 50, y, 50, BAR_ROW), &value, N::fg(), 13.0, Family::Mono, 0.0, HAlign::Right);
                y += BAR_ROW + 8;
            }
        }
        _ => {
            let mut y = PAD;
            let s = ctx.series;
            for (name, hist) in [("cpu", &s.cpu), ("ram", &s.ram)] {
                b.label(x, y, LABEL_H, name);
                b.text(Rect::new(x + w - 60, y, 60, LABEL_H), &pct(hist.last()), N::fg(), 13.0, Family::Mono, 0.0, HAlign::Right);
                y += LABEL_H + 4;
                b.rect(Rect::new(x, y + GRAPH_H - 1, w, 1), N::track(), 0.0); // baseline
                b.graph(Rect::new(x, y, w, GRAPH_H), hist.scaled(1.0), ctx.live.scroll, color(name));
                y += GRAPH_H + 14;
            }
            rings(&mut b, ctx, y + 6, values(ctx, true));
        }
    }
    b.done()
}
