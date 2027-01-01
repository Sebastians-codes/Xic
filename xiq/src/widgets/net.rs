//! Network, three designs — all with the sys panel's controls:
//! - Graphs: connection + Wi-Fi toggle, VPN rows (click to connect /
//!   disconnect, the lock's shackle drops shut), live down / up graphs.
//! - Compact: connection, VPN lock and both rates on two lines.
//! - Networks: the Wi-Fi list (click to join) and VPNs, rates below.

use super::*;
use crate::services::sys::NETS_SHOWN;

const ROW_H: u32 = 22;
const ITEM_H: u32 = 28;
const LABEL_H: u32 = 18;
const GRAPH_H: u32 = 34;

/// "1.2 MB/s"-style rate.
pub fn rate(bps: f32) -> String {
    match bps {
        b if b >= 1e9 => format!("{:.1} GB/s", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB/s", b / 1e6),
        b if b >= 1e3 => format!("{:.0} kB/s", b / 1e3),
        b => format!("{:.0} B/s", b),
    }
}

fn connection(ctx: &Ctx) -> String {
    let route = &ctx.stats.route;
    if route.starts_with("en") || route.starts_with("eth") {
        "wired".to_string()
    } else if let Some(n) = ctx.snap.nets.iter().find(|n| n.connected) {
        n.ssid.clone()
    } else if route.is_empty() {
        "offline".to_string()
    } else {
        route.clone()
    }
}

pub fn size(style: u8, ctx: &Ctx) -> (u32, u32) {
    let vpns = ctx.snap.vpns.len() as u32;
    let nets = if ctx.snap.wifi_on { ctx.snap.nets.len().min(NETS_SHOWN) as u32 } else { 0 };
    match style {
        1 => (300, PAD + ROW_H + 6 + ROW_H + PAD),
        2 => {
            let vpn_part = if vpns > 0 { 8 + LABEL_H + 4 + vpns * ITEM_H } else { 0 };
            (300, PAD + ROW_H + 4 + nets.max(1) * ITEM_H + vpn_part + 10 + ROW_H + PAD)
        }
        _ => (300, PAD + ROW_H + 6 + vpns * ITEM_H + 6 + 2 * (LABEL_H + 4 + GRAPH_H + 12) + PAD - 12),
    }
}

/// The VPN lock icon from x, centred (shut) on the line y = `cy`, at scale
/// `s` (1 = 12 wide, ~13 tall: for 13 px text): shackle up = open.
fn lock(b: &mut B, x: f32, cy: f32, s: f32, shut: f32, c: [u8; 4]) {
    // Shut, the icon runs from 4.4·s above the body's top to its bottom
    // (9·s): centring that span puts the body's top 2.3·s above `cy`.
    let top = cy - 2.3 * s;
    b.rect(Rect::new(x.round() as u32, top.round() as u32, (12.0 * s).round() as u32, (9.0 * s).round() as u32), c, 2.0 * s);
    let lift = (1.0 - shut) * 4.0 * s;
    b.out.push(Item::Arc {
        cx: x + 6.0 * s + (1.0 - shut) * 2.0 * s,
        cy: top + 0.5 * s - lift,
        r: 4.0 * s,
        width: 1.8 * s,
        start: -std::f32::consts::FRAC_PI_2,
        sweep: std::f32::consts::PI,
        color: c,
    });
}

/// A clickable list row: dot, name, right value.
fn row(b: &mut B, y: u32, name: &str, value: &str, active: bool, t: Target) {
    let (x, w) = (b.x, b.w);
    let r = Rect::new(x - 8, y, w + 16, ITEM_H);
    if b.hovered(t) {
        b.rect(r, N::hover_tint(), 8.0);
    } else if active {
        b.rect(r, N::sel_tint(), 8.0);
    }
    b.circle((x + 3) as f32, (y + ITEM_H / 2) as f32, 2.5, if active { N::accent() } else { N::dot() });
    let c = if active { N::fg() } else { N::dim() };
    b.text(Rect::new(x + 16, y, w - 16 - 80, ITEM_H), name, c, 13.0, Family::Sans, 0.0, HAlign::Left);
    if !value.is_empty() {
        b.text(Rect::new(x + w - 80, y, 80, ITEM_H), value, N::dim(), 12.0, Family::Mono, 0.0, HAlign::Right);
    }
    b.hit(r, t);
}

/// Connection name + Wi-Fi toggle header.
fn header(b: &mut B, ctx: &Ctx, y: u32) {
    let (x, w) = (b.x, b.w);
    b.text(Rect::new(x, y, w - 90, ROW_H), &connection(ctx), N::fg(), 13.0, Family::Sans, 0.0, HAlign::Left);
    b.text(Rect::new(x + w - 70, y, 40, ROW_H), "wifi", N::dim(), 11.0, Family::Sans, 1.2, HAlign::Right);
    toggle(b, x + w - 22, y, ROW_H, ctx.snap.wifi_on, Target::SysWifi);
}

fn graphs(b: &mut B, ctx: &Ctx, mut y: u32) {
    let (x, w) = (b.x, b.w);
    let s = ctx.series;
    let scale = s.rx.max().max(s.tx.max()).max(64e3); // never zoom into noise
    let [into, out] = N::accents::into_and_out();
    for (label, hist, color) in [("down", &s.rx, into), ("up", &s.tx, out)] {
        b.label(x, y, LABEL_H, label);
        b.text(Rect::new(x + w - 90, y, 90, LABEL_H), &rate(hist.last()), N::fg(), 12.0, Family::Mono, 0.0, HAlign::Right);
        y += LABEL_H + 4;
        b.rect(Rect::new(x, y + GRAPH_H - 1, w, 1), N::track(), 0.0);
        b.graph(Rect::new(x, y, w, GRAPH_H), hist.scaled(scale), ctx.live.scroll, color);
        y += GRAPH_H + 12;
    }
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    let mut y = PAD;
    let snap = ctx.snap;
    let vpn_rows = |b: &mut B, mut y: u32| -> u32 {
        for (i, v) in snap.vpns.iter().enumerate() {
            let t = Target::SysVpn(i as u8);
            let r = Rect::new(b.x - 8, y, b.w + 16, ITEM_H);
            if b.hovered(t) {
                b.rect(r, N::hover_tint(), 8.0);
            }
            let c = if v.active { mix(N::dim(), N::fg(), ctx.live.lock) } else { N::dim() };
            lock(b, b.x as f32, y as f32 + ITEM_H as f32 / 2.0, 1.0, if v.active { ctx.live.lock } else { 0.0 }, c);
            let nc = if v.active { N::fg() } else { N::dim() };
            b.text(Rect::new(b.x + 22, y, b.w - 22 - 80, ITEM_H), &v.name, nc, 13.0, Family::Sans, 0.0, HAlign::Left);
            let st = if v.active { "connected" } else { "connect" };
            b.text(Rect::new(b.x + b.w - 80, y, 80, ITEM_H), st, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Right);
            b.hit(r, t);
            y += ITEM_H;
        }
        y
    };
    match style {
        1 => {
            // name ........ lock vpn
            // ↓ 543 kB/s   ↑ 4 kB/s
            b.text(Rect::new(x, y, w / 2, ROW_H), &connection(ctx), N::fg(), 13.0, Family::Sans, 0.0, HAlign::Left);
            if let Some(v) = snap.vpns.iter().find(|v| v.active) {
                // (A smaller lock, level with the 11 px name.)
                let tw = w / 2 - 18;
                b.text(Rect::new(x + w - 18 - tw, y, tw, ROW_H), &v.name, N::dim(), 11.0, Family::Sans, 0.0, HAlign::Right);
                lock(&mut b, (x + w - 10) as f32, y as f32 + ROW_H as f32 / 2.0, 0.8, ctx.live.lock, N::accent());
            }
            y += ROW_H + 6;
            let s = ctx.series;
            // Each arrow in the colour its graph has in the other design.
            let several = N::accents::several();
            let [into, out] = if several { N::accents::into_and_out().map(N::quiet_ink) } else { [N::fg(), N::dim()] };
            let [down, up] = [rate(s.rx.last()), rate(s.tx.last())];
            let wide = |b: &B, text: &str| b.fonts.measure(Family::Mono, text, 12.0, 0.0);
            let arrow = wide(&b, "\u{2193} ");
            b.text(Rect::new(x, y, arrow, ROW_H), "\u{2193}", into, 12.0, Family::Mono, 0.0, HAlign::Left);
            b.text(Rect::new(x + arrow, y, w / 2 - arrow, ROW_H), &down, N::fg(), 12.0, Family::Mono, 0.0, HAlign::Left);
            let long = wide(&b, &up);
            b.text(Rect::new(x + w / 2, y, w / 2, ROW_H), &up, N::dim(), 12.0, Family::Mono, 0.0, HAlign::Right);
            b.text(Rect::new((x + w).saturating_sub(long + arrow), y, arrow, ROW_H), "\u{2191}", out, 12.0, Family::Mono, 0.0, HAlign::Left);
        }
        2 => {
            b.label(x, y, ROW_H, "wifi");
            toggle(&mut b, x + w - 22, y, ROW_H, snap.wifi_on, Target::SysWifi);
            y += ROW_H + 4;
            if snap.wifi_on && !snap.nets.is_empty() {
                for (i, n) in snap.nets.iter().enumerate().take(NETS_SHOWN) {
                    row(&mut b, y, &n.ssid, &format!("{}%", n.signal), n.connected, Target::SysNet(i as u8));
                    y += ITEM_H;
                }
            } else {
                let msg = if snap.wifi_on { "no networks" } else { "wifi is off" };
                b.text(Rect::new(x, y, w, ITEM_H), msg, N::dim(), 13.0, Family::Sans, 0.0, HAlign::Left);
                y += ITEM_H;
            }
            if !snap.vpns.is_empty() {
                y += 8;
                b.label(x, y, LABEL_H, "vpn");
                y = vpn_rows(&mut b, y + LABEL_H + 4);
            }
            y += 10;
            let s = ctx.series;
            let line = format!("{}   \u{2193} {}   \u{2191} {}", connection(ctx), rate(s.rx.last()), rate(s.tx.last()));
            b.text(Rect::new(x, y, w, ROW_H), &line, N::dim(), 11.0, Family::Mono, 0.0, HAlign::Left);
        }
        _ => {
            header(&mut b, ctx, y);
            y += ROW_H + 6;
            y = vpn_rows(&mut b, y);
            graphs(&mut b, ctx, y + 6);
        }
    }
    b.done()
}

#[cfg(test)]
mod tests {
    #[test]
    fn rates_read_well() {
        assert_eq!(super::rate(512.0), "512 B/s");
        assert_eq!(super::rate(12_345.0), "12 kB/s");
        assert_eq!(super::rate(3_400_000.0), "3.4 MB/s");
    }
}
