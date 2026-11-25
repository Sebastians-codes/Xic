//! Now-playing widget styles (pick one from the widget's right-click menu):
//!
//! - Full: the bar's panel as is (art, title, seek, transport).
//! - Cover: just the art, with title / artist on a glass label.
//! - Inline: a compact horizontal player — art, text, transport, progress.
//! - Minimal: title, artist and a progress line.
//! - Vinyl: the art as a record turning slowly while it plays (it coasts
//!   to a stop on pause), inside a progress ring, transport below.
//! - Wave: no card at all — the turning record with spectrum bars
//!   radiating out of it, bass at the top, mirrored left and right; click
//!   the record to play / pause.

use super::*;
use crate::ui::render::path::Icon;

pub const STYLES: [&str; 6] = ["Full", "Cover", "Inline", "Minimal", "Vinyl", "Wave"];
pub const VINYL: u8 = 4;
pub const WAVE: u8 = 5;
/// Wave: record radius and the longest a bar gets.
const WAVE_R: f32 = 62.0;
const WAVE_BAR: f32 = 46.0;
/// Bars taper toward the bottom (where the text sits) to this length.
const WAVE_BAR_BOTTOM: f32 = 14.0;

/// Where the wave player's text starts: just under the tapered bars.
fn wave_text_y(body_w: u32) -> u32 {
    (body_w as f32 / 2.0 + WAVE_R + 6.0 + WAVE_BAR_BOTTOM + 8.0) as u32
}

/// Square art edge (px) a style shows (0 = the panel's own size).
pub fn art_size(style: u8) -> u32 {
    match style {
        1 => 240,
        2 => 48,
        4 => 132,
        5 => 2 * WAVE_R as u32,
        _ => 0,
    }
}

pub fn size(style: u8) -> (u32, u32) {
    match style {
        1 => (240, 240),
        2 => (360, 76),
        3 => (300, 68),
        4 => (220, 252),
        5 => {
            let d = 2 * (WAVE_R + 6.0 + WAVE_BAR + 4.0) as u32;
            (d, wave_text_y(d) + 40)
        }
        _ => (300, 300), // Full: replaced by the panel geometry
    }
}

fn frac(ctx: &Ctx) -> f32 {
    let len = ctx.np.length_us as f64 / 1e6;
    if len > 0.0 { (ctx.np_pos / len).clamp(0.0, 1.0) as f32 } else { 0.0 }
}

/// The art, if it's square (any size: a scaled widget asks for art at its
/// scaled size, and the renderer fits it to the rect).
fn art<'a>(ctx: &Ctx<'a>, _s: u32) -> Option<&'a Arc<Vec<u32>>> {
    ctx.art.filter(|px| {
        let n = (px.len() as f64).sqrt() as usize;
        n > 0 && n * n == px.len()
    })
}

fn art_edge(px: &[u32]) -> u32 {
    (px.len() as f64).sqrt() as u32
}

/// Art at `r` (square), or the ♫ placeholder.
fn art_or_placeholder(b: &mut B, ctx: &Ctx, r: Rect, radius: f32) {
    match art(ctx, r.w) {
        Some(px) => b.out.push(Item::Image { rect: r, radius, px: px.clone() }),
        None => {
            b.rect(r, N::track(), radius);
            let ns = (r.w / 3).max(8);
            b.out.push(Item::Icon { rect: Rect::new(r.x + (r.w - ns) / 2, r.y + (r.h - ns) / 2, ns, ns), icon: Icon::Notes, color: N::dim() });
        }
    }
}

/// The record's art turned by `angle`: on a track change the new art
/// fades in over the old one (turning with it).
#[allow(clippy::too_many_arguments)]
fn disc(b: &mut B, ctx: &Ctx, cx: f32, cy: f32, r: f32, angle: f32, px: &Arc<Vec<u32>>) {
    let fade = ctx.live.art_fade.clamp(0.0, 1.0);
    let prev = ctx.live.art_prev.as_ref().filter(|p| fade < 1.0 && art_edge(p).pow(2) as usize == p.len() && !p.is_empty());
    if let Some(p) = prev {
        b.out.push(Item::Disc { cx, cy, r, angle, size: art_edge(p), px: p.clone(), alpha: 1.0 });
    }
    let alpha = if prev.is_some() { fade } else { 1.0 };
    b.out.push(Item::Disc { cx, cy, r, angle, size: art_edge(px), px: px.clone(), alpha });
}

/// Prev / play-pause / next centred on `cx` at `cy`, icon size `s`.
fn transport(b: &mut B, ctx: &Ctx, cx: u32, cy: u32, s: u32, gap: u32) {
    let y = cy - s / 2;
    let items = [(Target::Prev, Icon::Prev, cx - s / 2 - gap - s), (Target::PlayPause, if ctx.np.playing { Icon::Pause } else { Icon::Play }, cx - s / 2), (Target::Next, Icon::Next, cx + s / 2 + gap)];
    for (t, icon, x) in items {
        let c = if t == Target::PlayPause || b.hovered(t) { N::fg() } else { N::dim() };
        b.out.push(Item::Icon { rect: Rect::new(x, y, s, s), icon, color: c });
        b.hit(Rect::new(x.saturating_sub(gap / 2), y.saturating_sub(6), s + gap, s + 12), t);
    }
}

/// A thin progress line with a seek target.
fn progress(b: &mut B, ctx: &Ctx, r: Rect) {
    b.rect(r, N::track(), r.h as f32 / 2.0);
    let fw = (r.w as f32 * frac(ctx)).round() as u32;
    if fw > 0 {
        b.rect(Rect::new(r.x, r.y, fw, r.h), N::accent(), r.h as f32 / 2.0);
    }
    b.hits.push(Hit { area: Rect::new(r.x, r.y.saturating_sub(5), r.w, r.h + 10), track: r, target: Target::Seek });
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, F as f32);
    let (x, w) = (b.x, b.w);
    let np = ctx.np;
    // No player: keep the widget up with a placeholder and no controls.
    let idle = np.player.is_empty();
    let title: &str = if idle { "Nothing playing" } else { &np.title };
    match style {
        1 => {
            // Cover: art edge to edge, a floating glass label.
            art_or_placeholder(&mut b, ctx, Rect::new(F, 0, body_w, h), RADIUS);
            let lr = Rect::new(F + 10, h - 62, body_w - 20, 52);
            b.rect(lr, with_alpha(N::bg(), 0.82), 12.0);
            b.text(Rect::new(lr.x + 12, lr.y + 6, lr.w - 24, 20), title, N::fg(), 13.0, Family::Sans, 0.0, HAlign::Left);
            b.text(Rect::new(lr.x + 12, lr.y + 26, lr.w - 24, 18), &np.artist, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Left);
            let pw = ((lr.w - 24) as f32 * frac(ctx)).round() as u32;
            b.rect(Rect::new(lr.x + 12, lr.y + lr.h - 5, lr.w - 24, 2), N::track(), 1.0);
            if pw > 0 {
                b.rect(Rect::new(lr.x + 12, lr.y + lr.h - 5, pw, 2), N::accent(), 1.0);
            }
        }
        2 => {
            // Inline: [art] title/artist ......... ⏮ ⏯ ⏭, progress below.
            let a = art_size(2);
            art_or_placeholder(&mut b, ctx, Rect::new(F + 12, 12, a, a), 10.0);
            let tx = F + 12 + a + 12;
            let tw = body_w - (tx - F) - 120;
            b.text(Rect::new(tx, 13, tw, 20), title, N::fg(), 13.0, Family::Sans, 0.0, HAlign::Left);
            b.text(Rect::new(tx, 33, tw, 18), &np.artist, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Left);
            transport(&mut b, ctx, F + body_w - 60, 30, 14, 14);
            progress(&mut b, ctx, Rect::new(tx, h - 14, body_w - (tx - F) - 16, 3));
        }
        3 => {
            // Minimal: just the words and a line.
            b.text(Rect::new(x, 12, w, 20), title, N::fg(), 13.0, Family::Sans, 0.0, HAlign::Left);
            b.text(Rect::new(x, 31, w, 18), &np.artist, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Left);
            progress(&mut b, ctx, Rect::new(x, h - 14, w, 3));
        }
        4 => {
            // Vinyl: disc art inside a ring that fills with the track.
            let a = art_size(4);
            let (cx, cy) = ((F + body_w / 2) as f32, 16.0 + a as f32 / 2.0 + 10.0);
            let ring_r = a as f32 / 2.0 + 9.0;
            b.ring(cx, cy, ring_r, 3.0, frac(ctx), N::accent());
            let ar = Rect::new((cx - a as f32 / 2.0) as u32, (cy - a as f32 / 2.0) as u32, a, a);
            match art(ctx, a) {
                Some(px) => {
                    // Quantized so the rim moves ~1 px per distinct frame:
                    // between those the frame is identical and skipped.
                    let r = a as f32 / 2.0;
                    let angle = (ctx.live.spin * r).round() / r;
                    disc(&mut b, ctx, cx, cy, r, angle, px);
                    // A couple of faint grooves sell the record.
                    for gr in [r * 0.62, r * 0.82] {
                        b.out.push(Item::Arc { cx, cy, r: gr, width: 1.0, start: 0.0, sweep: std::f32::consts::TAU, color: with_alpha(N::bg(), 0.25) });
                    }
                }
                None => art_or_placeholder(&mut b, ctx, ar, a as f32 / 2.0),
            }
            b.circle(cx, cy, 7.0, N::bg()); // the spindle hole
            let ty = (cy + ring_r + 12.0) as u32;
            b.text(Rect::new(x, ty, w, 20), title, N::fg(), 13.0, Family::Sans, 0.0, HAlign::Center);
            b.text(Rect::new(x, ty + 19, w, 18), &np.artist, N::dim(), 12.0, Family::Sans, 0.0, HAlign::Center);
            transport(&mut b, ctx, F + body_w / 2, h - 22, 14, 18);
        }
        5 => {
            // No card: a transparent shape keeps the detach morph working.
            if let Some(Item::Droplet { color, .. }) = b.out.first_mut() {
                *color = [0, 0, 0, 0];
            }
            let a = art_size(WAVE);
            let (cx, cy) = ((F + body_w / 2) as f32, (body_w / 2) as f32);
            // 64 bars: the 32 bands mirrored, bass at the top.
            let n = crate::services::spectrum::BANDS;
            let lens: Vec<f32> = (0..2 * n)
                .map(|i| {
                    let band = if i < n { i } else { 2 * n - 1 - i };
                    let v = ctx.live.bands.get(band).copied().unwrap_or(0.0);
                    // Full length at the top, tapering to the bottom.
                    let a = std::f32::consts::TAU * i as f32 / (2 * n) as f32;
                    let max = WAVE_BAR_BOTTOM + (WAVE_BAR - WAVE_BAR_BOTTOM) * (1.0 + a.cos()) / 2.0;
                    (2.0 + v * max).round() // 1 px steps: still frames repeat
                })
                .collect();
            b.out.push(Item::Rays { cx, cy, r0: WAVE_R + 6.0, width: 3.0, lens: Arc::new(lens), color: with_alpha(N::accent(), 0.85) });
            let r = WAVE_R;
            match art(ctx, a) {
                Some(px) => {
                    let angle = (ctx.live.spin * r).round() / r;
                    disc(&mut b, ctx, cx, cy, r, angle, px);
                }
                None => {
                    b.circle(cx, cy, r, N::bg());
                    let ns = a / 3;
                    b.out.push(Item::Icon { rect: Rect::new((cx - ns as f32 / 2.0) as u32, (cy - ns as f32 / 2.0) as u32, ns, ns), icon: Icon::Notes, color: N::dim() });
                }
            }
            // Progress as a thin ring hugging the record.
            b.out.push(Item::Arc { cx, cy, r: r + 2.5, width: 2.0, start: 0.0, sweep: std::f32::consts::TAU * frac(ctx), color: N::accent() });
            if !np.playing {
                b.circle(cx, cy, 18.0, with_alpha(N::bg(), 0.8));
                b.out.push(Item::Icon { rect: Rect::new(cx as u32 - 6, cy as u32 - 7, 14, 14), icon: Icon::Play, color: N::fg() });
            }
            let disc = Rect::new((cx - r) as u32, (cy - r) as u32, 2 * r as u32, 2 * r as u32);
            b.hit(disc, Target::PlayPause);
            // Title / artist (no card behind them: the applet's text shadow
            // is on by default for this design).
            let ty = wave_text_y(body_w);
            b.text(Rect::new(x, ty, w, 20), title, N::fg(), 13.0, Family::Sans, 0.0, HAlign::Center);
            b.text(Rect::new(x, ty + 20, w, 18), &np.artist, mix(N::dim(), N::fg(), 0.4), 12.0, Family::Sans, 0.0, HAlign::Center);
        }
        _ => {}
    }
    let (items, hits) = b.done();
    (items, if idle { Vec::new() } else { hits })
}
