//! What the lock screen draws: the output's xiq wallpaper, blurred and
//! dimmed; on the main output a big clock, the date and a frosted password
//! pill (a dot per typed character), with a line for "checking…", a wrong
//! password (the pill shakes) or Caps Lock.

use std::path::Path;

use crate::config as N;
use crate::ui::render::fb::{Buf, Rect};
use crate::ui::render::font::{Family, FontSet};
use crate::ui::scene::{Align, HAlign, Item, Style};

/// Where the password check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Wrong,
}

/// Everything a frame shows (beyond the background).
pub struct View<'a> {
    pub main: bool,
    pub clock: &'a str,
    pub date: &'a str,
    pub typed: usize,
    pub status: Status,
    pub caps: bool,
    /// The pill's sideways shake (px, layout), after a wrong password.
    pub shake: f32,
}

/// The output's background, `w`×`h`: its wallpaper cover-scaled, blurred
/// (worked out at a quarter of the size, then scaled back up) and dimmed;
/// the theme background if there's none.
pub fn background(path: Option<&Path>, w: u32, h: u32) -> Vec<u32> {
    let bg = N::bg();
    let flat = 0xFF00_0000 | (bg[0] as u32) << 16 | (bg[1] as u32) << 8 | bg[2] as u32;
    let img = path.and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::bar::art::decode(&d));
    let Some(img) = img else { return vec![flat; (w * h) as usize] };
    let (w4, h4) = ((w / 4).max(1), (h / 4).max(1));
    let small = crate::services::wallpaper::cover_scale(&img.rgba, img.w, img.h, w4, h4);
    // Three planes, box-blurred three times (≈ Gaussian), dimmed toward the
    // theme background so the text reads on any wallpaper.
    let mut planes: Vec<Vec<f32>> = (0..3).map(|c| small.iter().map(|p| ((p >> (16 - 8 * c)) & 255) as f32).collect()).collect();
    let r = (w4 / 90).max(2) as usize;
    let mut tmp = vec![0f32; (w4 * h4) as usize];
    for p in &mut planes {
        for _ in 0..3 {
            blur_pass(p, &mut tmp, w4 as usize, h4 as usize, r, true);
            blur_pass(&tmp, p, w4 as usize, h4 as usize, r, false);
        }
    }
    let dim = |v: f32, b: u8| v * 0.55 + b as f32 * 0.25;
    let mut out = vec![0u32; (w * h) as usize];
    let (sx, sy) = (w4 as f32 / w as f32, h4 as f32 / h as f32);
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (h4 - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h4 as usize - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (w4 - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w4 as usize - 1);
            let mut c = [0u32; 3];
            for (k, p) in planes.iter().enumerate() {
                let at = |xx: usize, yy: usize| p[yy * w4 as usize + xx];
                let v = (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty) + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty;
                c[k] = dim(v, bg[k]).round().clamp(0.0, 255.0) as u32;
            }
            out[(y * w + x) as usize] = 0xFF00_0000 | c[0] << 16 | c[1] << 8 | c[2];
        }
    }
    out
}

fn blur_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horiz: bool) {
    let (n, lines) = if horiz { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| if horiz { line * w + i } else { i * w + line };
    for line in 0..lines {
        // Edges clamped (repeat the border pixel): no dark rim.
        let at = |i: i64| src[idx(line, i.clamp(0, n as i64 - 1) as usize)];
        let mut acc: f32 = (-(r as i64)..=r as i64).map(at).sum();
        let k = (2 * r + 1) as f32;
        for i in 0..n {
            dst[idx(line, i)] = acc / k;
            acc += at(i as i64 + r as i64 + 1) - at(i as i64 - r as i64);
        }
    }
}

/// Draw a frame into `b` (`w`×`h` pixels): the background, then on the main
/// output the clock, date and password pill.
pub fn frame(b: &mut Buf, bg: &[u32], w: u32, h: u32, v: &View, fonts: &FontSet) {
    let n = (w * h) as usize;
    if bg.len() >= n && b.px.len() >= n {
        b.px[..n].copy_from_slice(&bg[..n]);
    }
    if !v.main {
        return;
    }
    // Layout in a 1080p-ish frame scaled to this output's height.
    let k = h as f32 / 1080.0;
    let px = |v: f32| (v * k).round() as u32;
    let cx = w / 2;
    let mut items: Vec<Item> = Vec::new();
    let text = |items: &mut Vec<Item>, r: Rect, s: &str, c: [u8; 4], size: f32, fam: Family, track: f32| {
        items.push(Item::Text { rect: r, text: s.to_string(), color: c, size, family: fam, tracking: track, halign: HAlign::Center, valign: Align::Center, clip: false, tag: None });
    };
    let clock_y = (h as f32 * 0.30) as u32;
    text(&mut items, Rect::new(0, clock_y, w, px(150.0)), v.clock, N::fg(), 130.0 * k, Family::Mono, 0.0);
    text(&mut items, Rect::new(0, clock_y + px(150.0), w, px(36.0)), v.date, N::dim(), 20.0 * k, Family::Sans, 3.0 * k);

    // The password pill (frosted), shaking sideways after a wrong one.
    let (pw, ph) = (px(380.0), px(56.0));
    let py = (h as f32 * 0.62) as u32;
    let shake = (v.shake * k).round() as i32;
    let px0 = (cx as i32 - pw as i32 / 2 + shake).max(0) as u32;
    let pill = Rect::new(px0, py, pw, ph);
    let mut fill = N::bg();
    fill[3] = 150;
    items.push(Item::Panel { rect: pill, style: Style::default().bg(fill).radius(ph as f32 / 2.0), tag: None });
    let rim = match v.status {
        Status::Wrong => N::ERROR,
        Status::Checking => N::accent(),
        Status::Idle => [255, 255, 255, 40],
    };
    let mut rim_items = rim_ring(pill, ph as f32 / 2.0, rim, 1.5 * k);
    items.append(&mut rim_items);
    if v.typed == 0 {
        let hint = if v.status == Status::Checking { "checking…" } else { "password" };
        text(&mut items, pill, hint, N::dim(), 17.0 * k, Family::Sans, 1.0 * k);
    } else {
        // A dot per character (the last 24), centred.
        let shown = v.typed.min(24) as u32;
        let (d, gap) = (px(10.0).max(4), px(8.0).max(3));
        let row = shown * d + (shown - 1) * gap;
        let mut x = pill.x + pill.w.saturating_sub(row) / 2;
        let y = pill.y + (pill.h - d) / 2;
        let c = if v.status == Status::Checking { N::dim() } else { N::accent() };
        for _ in 0..shown {
            items.push(Item::Pill { x: x as f32, y: y as f32, w: d as f32, h: d as f32, color: c });
            x += d + gap;
        }
    }
    let note = match (v.status, v.caps) {
        (Status::Wrong, _) => Some(("wrong password", N::ERROR)),
        (_, true) => Some(("caps lock is on", N::accent())),
        (Status::Checking, false) => Some(("checking…", N::dim())),
        _ => None,
    };
    if let Some((s, c)) = note {
        text(&mut items, Rect::new(0, py + ph + px(14.0), w, px(28.0)), s, c, 15.0 * k, Family::Sans, 1.0 * k);
    }
    crate::ui::scene::CpuRenderer::new(fonts).render(&items, b);
}

/// A thin ring around a rounded rect: the rect as an outer fill minus an
/// inner one is awkward with flat fills, so: four straight sides and four
/// corner arcs.
fn rim_ring(r: Rect, radius: f32, c: [u8; 4], width: f32) -> Vec<Item> {
    let (x0, y0, x1, y1) = (r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32);
    let rr = radius.min(r.h as f32 / 2.0);
    let hw = width / 2.0;
    let mut v = vec![
        Item::Line { x0: x0 + rr, y0: y0 + hw, x1: x1 - rr, y1: y0 + hw, width, color: c },
        Item::Line { x0: x0 + rr, y0: y1 - hw, x1: x1 - rr, y1: y1 - hw, width, color: c },
    ];
    let pi = std::f32::consts::PI;
    // Left and right caps (the pill's ends are half circles).
    v.push(Item::Arc { cx: x0 + rr, cy: (y0 + y1) / 2.0, r: rr - hw, width, start: pi, sweep: pi, color: c });
    v.push(Item::Arc { cx: x1 - rr, cy: (y0 + y1) / 2.0, r: rr - hw, width, start: 0.0, sweep: pi, color: c });
    v
}
