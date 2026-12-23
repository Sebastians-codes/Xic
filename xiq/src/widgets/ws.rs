//! Workspaces (this monitor's), three designs — click one to go there:
//! - Dots: like the bar's, the active one a wide accent pill.
//! - Numbers: a tile per workspace; the active one filled, a dot under
//!   the ones with windows.
//! - Overview: a card per workspace with its windows' app icons.

use super::*;

pub const STYLES: [&str; 3] = ["Dots", "Numbers", "Overview"];

/// One workspace as the applet shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct WsView {
    pub id: i64,
    /// Its label: its name, else its number.
    pub label: String,
    pub active: bool,
    /// The switch animation (0 … 1 active), shared with the bar's dots:
    /// the highlight slides from the old one to the new.
    pub act: f32,
    pub urgent: bool,
    /// Its windows' icons (already the right size), at most a few.
    pub icons: Vec<Option<Arc<Vec<u32>>>>,
    pub windows: usize,
}

const DOT: f32 = 10.0;
const TILE: u32 = 40;
const CARD_H: u32 = 38;
/// Overview: the gap between rows, and the drawn icon edge (they're
/// fetched at 24 and scaled down a touch).
const GAP: u32 = 4;
const ICON_DRAW: u32 = 20;
const HEAD_H: u32 = 18;

fn n(ctx: &Ctx) -> u32 {
    ctx.ws.len().max(1) as u32
}

pub fn size(style: u8, ctx: &Ctx) -> (u32, u32) {
    let n = n(ctx);
    match style {
        1 => {
            let cols = n.min(5);
            let rows = n.div_ceil(5);
            (PAD * 2 + cols * TILE + (cols - 1) * 8, PAD * 2 + rows * TILE + (rows - 1) * 8)
        }
        2 => (280, PAD * 2 + HEAD_H + 8 + n * CARD_H + (n - 1) * GAP),
        _ => (PAD * 2 + n * 26 + 18, PAD * 2 + 14),
    }
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    let y = PAD;
    match style {
        1 => {
            for (k, ws) in ctx.ws.iter().enumerate() {
                let (c, r) = (k as u32 % 5, k as u32 / 5);
                let rect = Rect::new(x + c * (TILE + 8), y + r * (TILE + 8), TILE, TILE);
                let t = Target::Workspace(ws.id);
                let rest = if b.hovered(t) {
                    N::sel_tint()
                } else if ws.urgent {
                    with_alpha(N::ERROR, 0.4)
                } else {
                    N::hover_tint()
                };
                // The fill fades across from the old tile to the new.
                b.rect(rect, mix(rest, N::accent(), ws.act), 12.0);
                let col = mix(N::fg_on(&[rest]), N::on_accent(), ws.act);
                b.text(Rect::new(rect.x, rect.y, rect.w, rect.h - 4), &ws.label, col, 15.0, Family::Mono, 0.0, HAlign::Center);
                if ws.windows > 0 && ws.act < 0.99 {
                    b.out.push(Item::Pill { x: (rect.x + rect.w / 2) as f32 - 2.5, y: (rect.bottom() - 9) as f32, w: 5.0, h: 5.0, color: with_alpha(N::dim(), 1.0 - ws.act) });
                }
                b.hit(rect, t);
            }
        }
        2 => {
            // Header: the label, and how many windows are open in all.
            b.label(x, y, HEAD_H, "workspaces");
            let total: usize = ctx.ws.iter().map(|w| w.windows).sum();
            if total > 0 {
                let s = if total == 1 { "1 window".to_string() } else { format!("{total} windows") };
                b.text(Rect::new(x, y, w, HEAD_H), &s, N::dim(), 11.0, Family::Sans, 0.0, HAlign::Right);
            }
            let top = y + HEAD_H + 8;
            // The highlight slides between rows: its y is the rows' blended
            // by their switch animations (old one fading out as the new one
            // fades in), so it travels from one to the other.
            let (sum, wy) = ctx.ws.iter().enumerate().fold((0.0f32, 0.0f32), |(s, wy), (k, ws)| (s + ws.act, wy + ws.act * (k as u32 * (CARD_H + GAP)) as f32));
            if sum > 0.01 {
                let hy = top as f32 + wy / sum;
                b.rect(Rect::new(x, hy.round() as u32, w, CARD_H), with_alpha(N::accent(), 0.16 * sum.min(1.0)), 10.0);
            }
            let mut cy = top;
            for ws in ctx.ws {
                let rect = Rect::new(x, cy, w, CARD_H);
                let t = Target::Workspace(ws.id);
                let hov = b.hovered(t);
                let occupied = ws.windows > 0;
                // Empty rows sit flat on the card; only occupied or hovered
                // ones get a surface (giving way to the highlight).
                let bg = if ws.urgent {
                    Some(with_alpha(N::ERROR, 0.22))
                } else if hov {
                    Some(N::sel_tint())
                } else if occupied {
                    Some(N::hover_tint())
                } else {
                    None
                };
                if let Some(bg) = bg.filter(|_| ws.act < 0.99) {
                    b.rect(rect, with_alpha(bg, 1.0 - ws.act), 10.0);
                }
                // A tiny status dot and the label, easing to the accent.
                let mid = (rect.y + rect.h / 2) as f32;
                let c = if ws.urgent { N::ERROR } else if occupied { N::dim() } else { N::dot() };
                b.out.push(Item::Pill { x: (rect.x + 8) as f32, y: mid - 2.0, w: 4.0, h: 4.0, color: mix(c, N::accent(), ws.act) });
                // The text lies on the row's own fill or, chosen, on the highlight.
                let under = [bg.unwrap_or([0; 4])];
                let chosen = [with_alpha(N::accent(), 0.16)];
                let base = if occupied || hov { N::fg_on(&under) } else { N::dim_on(&under) };
                let lc = mix(base, N::quiet_on(&chosen, N::accent()), ws.act);
                b.text(Rect::new(rect.x + 22, rect.y, 28, rect.h), &ws.label, lc, 14.0, Family::Sans, 0.0, HAlign::Left);
                // "n windows" after the label, then as many icons as fit
                // between it and the right edge (right to left; "+n" past
                // what fits).
                let mut text_end = rect.x + 50;
                if occupied {
                    let s = if ws.windows == 1 { "1 window".to_string() } else { format!("{} windows", ws.windows) };
                    let sc = mix(N::dim_on(&under), N::quiet_on(&chosen, mix(N::dim(), N::accent(), 0.35)), ws.act);
                    let tw = ctx.fonts.measure(Family::Sans, &s, 11.0, 0.0);
                    b.text(Rect::new(rect.x + 50, rect.y, tw + 2, rect.h), &s, sc, 11.0, Family::Sans, 0.0, HAlign::Left);
                    text_end += tw + 12;
                }
                let step = ICON_DRAW + 4;
                let room = (rect.right() - 10).saturating_sub(text_end) + 4;
                let mut shown = ws.icons.len().min((room / step) as usize);
                if ws.windows > shown {
                    shown = shown.min((room.saturating_sub(step) / step) as usize); // room for "+n"
                }
                let mut ix = rect.right() - 10 - ICON_DRAW;
                if ws.windows > shown {
                    b.text(Rect::new(ix - 4, rect.y, ICON_DRAW + 8, rect.h), &format!("+{}", ws.windows - shown), N::dim(), 11.0, Family::Sans, 0.0, HAlign::Center);
                    ix = ix.saturating_sub(step);
                }
                for icon in ws.icons.iter().take(shown) {
                    let r = Rect::new(ix, rect.y + (rect.h - ICON_DRAW) / 2, ICON_DRAW, ICON_DRAW);
                    match icon {
                        Some(px) => b.out.push(Item::Image { rect: r, radius: 5.0, px: px.clone() }),
                        None => b.rect(r, N::sel_tint(), 5.0),
                    }
                    ix = ix.saturating_sub(step);
                }
                b.hit(rect, t);
                cy += CARD_H + GAP;
            }
        }
        _ => {
            // Dots: the active one a wide pill, occupied ones brighter.
            let cy = y as f32 + 7.0;
            let mut cx = x as f32 + 4.0;
            for ws in ctx.ws {
                let t = Target::Workspace(ws.id);
                // Width and colour ease with the switch, as in the bar.
                let wide = DOT + (26.0 - DOT) * ws.act;
                let rest = if b.hovered(t) {
                    N::fg()
                } else if ws.urgent {
                    N::ERROR
                } else if ws.windows > 0 {
                    N::dim()
                } else {
                    N::dot()
                };
                let col = mix(rest, N::accent(), ws.act);
                b.out.push(Item::Pill { x: cx, y: cy - DOT / 2.0, w: wide, h: DOT, color: col });
                let r = Rect::new((cx - 5.0) as u32, y, wide as u32 + 10, 14);
                b.hit(r, t);
                cx += wide + 16.0;
            }
        }
    }
    b.done()
}

/// Four workspaces for tests and previews (no icons).
#[cfg(test)]
pub fn sample() -> Vec<WsView> {
    (1..=4)
        .map(|k| WsView { id: k, label: k.to_string(), active: k == 2, act: (k == 2) as u8 as f32, urgent: false, icons: vec![None; (k as usize) % 3], windows: (k as usize) % 3 })
        .collect()
}
