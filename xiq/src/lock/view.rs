//! What the lock screen draws: the output's xiq wallpaper, blurred, dimmed
//! and vignetted; on the main output the date over a big clock, a frosted
//! glass password pill (a dot per typed character) with its status line,
//! the song playing (art, title, controls) and, on the boot lock, a switch
//! to the other compositor.

use std::path::Path;
use std::sync::Arc;

use crate::config as N;
use crate::config::border::Line;
use crate::ui::render::fb::{Buf, Rect};
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, Style};

/// Where the password check stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Checking,
    Wrong,
}

/// Something on the lock screen that takes a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Prev,
    PlayPause,
    Next,
    /// The switch to another compositor of this place among those offered.
    Session(u8),
}

/// The song playing, as shown.
pub struct Song<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub playing: bool,
    /// Square art (premultiplied ARGB) and its edge.
    pub art: Option<(&'a Arc<Vec<u32>>, u32)>,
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
    pub song: Option<Song<'a>>,
    /// The boot lock's switches to other compositors, by label ("Switch to
    /// niri"), the first one topmost.
    pub sessions: &'a [&'a str],
    pub hover: Option<Hit>,
}

/// The output's background, `w`×`h`: its wallpaper cover-scaled, blurred
/// (worked out at a quarter of the size, then scaled back up), dimmed and
/// darkened toward the edges; the theme background if there's none.
pub fn background(path: Option<&Path>, w: u32, h: u32) -> Vec<u32> {
    let bg = N::bg();
    let img = path.and_then(|p| std::fs::read(p).ok()).and_then(|d| crate::bar::art::decode(&d));
    let (w4, h4) = ((w / 4).max(1), (h / 4).max(1));
    let small = match &img {
        Some(img) => crate::services::wallpaper::cover_scale(&img.rgba, img.w, img.h, w4, h4),
        None => vec![0xFF00_0000 | (bg[0] as u32) << 16 | (bg[1] as u32) << 8 | bg[2] as u32; (w4 * h4) as usize],
    };
    let mut planes: Vec<Vec<f32>> = (0..3).map(|c| small.iter().map(|p| ((p >> (16 - 8 * c)) & 255) as f32).collect()).collect();
    let r = (w4 / 80).max(2) as usize;
    let mut tmp = vec![0f32; (w4 * h4) as usize];
    for p in &mut planes {
        for _ in 0..3 {
            blur_pass(p, &mut tmp, w4 as usize, h4 as usize, r, true);
            blur_pass(&tmp, p, w4 as usize, h4 as usize, r, false);
        }
    }
    let mut out = vec![0u32; (w * h) as usize];
    let (sx, sy) = (w4 as f32 / w as f32, h4 as f32 / h as f32);
    let (cxf, cyf) = (w as f32 / 2.0, h as f32 / 2.0);
    let rmax = (cxf * cxf + cyf * cyf).sqrt();
    for y in 0..h {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (h4 - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h4 as usize - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (w4 - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w4 as usize - 1);
            // Vignette: full brightness in the middle, ~55% in the corners.
            let (dx, dy) = (x as f32 - cxf, y as f32 - cyf);
            let d = ((dx * dx + dy * dy).sqrt() / rmax).min(1.0);
            let vig = 1.0 - 0.45 * d * d;
            let mut c = [0u32; 3];
            for (k, p) in planes.iter().enumerate() {
                let at = |xx: usize, yy: usize| p[yy * w4 as usize + xx];
                let v = (at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx) * (1.0 - ty) + (at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx) * ty;
                c[k] = ((v * 0.62 + bg[k] as f32 * 0.18) * vig).round().clamp(0.0, 255.0) as u32;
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

/// A frosted glass panel: a translucent fill, a faint rim and a brighter
/// highlight along its top edge.
fn glass(items: &mut Vec<Item>, r: Rect, radius: f32, k: f32) {
    let mut fill = N::bg();
    fill[3] = 120;
    items.push(Item::Panel { rect: r, style: Style::default().bg(fill).radius(radius), tag: None });
    // The top highlight: a short bright line inset from the corners.
    let (x0, x1, y) = (r.x as f32 + radius, r.right() as f32 - radius, r.y as f32 + 1.0 * k);
    items.push(Item::Line { x0, y0: y, x1, y1: y, width: 1.0 * k, color: [255, 255, 255, 46] });
}

/// Draw a frame into `b` (`w`×`h` pixels): the background, then on the main
/// output everything else. The click targets drawn.
pub fn frame(b: &mut Buf, bg: &[u32], w: u32, h: u32, v: &View, fonts: &FontSet) -> Vec<(Rect, Hit)> {
    let n = (w * h) as usize;
    if bg.len() >= n && b.px.len() >= n {
        b.px[..n].copy_from_slice(&bg[..n]);
    }
    let mut hits = Vec::new();
    if !v.main {
        return hits;
    }
    // Laid out for a 1080 px tall output, scaled to this one.
    let k = h as f32 / 1080.0;
    let px = |v: f32| (v * k).round() as u32;
    let cx = w / 2;
    let mut items: Vec<Item> = Vec::new();
    // What has an edge, and the colour that tells of something there.
    let mut rims: Vec<(Rect, f32, Option<[u8; 4]>)> = Vec::new();
    let text = |items: &mut Vec<Item>, r: Rect, s: &str, c: [u8; 4], size: f32, fam: Family, track: f32, ha: HAlign| {
        items.push(Item::Text { rect: r, text: s.to_string(), color: c, size, family: fam, tracking: track, halign: ha, valign: Align::Center, clip: true, tag: None });
    };
    let soft = |c: [u8; 4], a: f32| [c[0], c[1], c[2], (c[3] as f32 * a) as u8];

    // Date over the clock.
    let top = (h as f32 * 0.22) as u32;
    text(&mut items, Rect::new(0, top, w, px(30.0)), v.date, soft(N::accent(), 0.9), 17.0 * k, Family::Sans, 4.0 * k, HAlign::Center);
    text(&mut items, Rect::new(0, top + px(26.0), w, px(190.0)), v.clock, N::fg(), 168.0 * k, Family::Sans, -2.0 * k, HAlign::Center);

    // The password pill, shaking sideways after a wrong one.
    let (pw, ph) = (px(400.0), px(58.0));
    let py = (h as f32 * 0.56) as u32;
    let shake = (v.shake * k).round() as i32;
    let pill = Rect::new((cx as i32 - pw as i32 / 2 + shake).max(0) as u32, py, pw, ph);
    let rim = match v.status {
        Status::Wrong => Some(soft(N::ERROR, 0.9)),
        Status::Checking => Some(soft(N::accent(), 0.8)),
        Status::Idle => None,
    };
    glass(&mut items, pill, ph as f32 / 2.0, k);
    rims.push((pill, ph as f32 / 2.0, rim));
    if v.typed == 0 {
        let hint = if v.status == Status::Checking { "checking…" } else { "enter password" };
        text(&mut items, pill, hint, soft(N::fg(), 0.45), 16.0 * k, Family::Sans, 0.5 * k, HAlign::Center);
    } else {
        let shown = v.typed.min(24) as u32;
        let (d, gap) = (px(9.0).max(4), px(9.0).max(3));
        let row = shown * d + (shown - 1) * gap;
        let mut x = pill.x + pill.w.saturating_sub(row) / 2;
        let y = pill.y + (pill.h - d) / 2;
        let c = if v.status == Status::Checking { soft(N::fg(), 0.5) } else { N::accent() };
        for _ in 0..shown {
            items.push(Item::Pill { x: x as f32, y: y as f32, w: d as f32, h: d as f32, color: c });
            x += d + gap;
        }
    }
    let note = match (v.status, v.caps) {
        (Status::Wrong, _) => Some(("wrong password — try again", soft(N::ERROR, 0.95))),
        (_, true) => Some(("caps lock is on", soft(N::accent(), 0.95))),
        _ => None,
    };
    if let Some((s, c)) = note {
        text(&mut items, Rect::new(0, py + ph + px(16.0), w, px(26.0)), s, c, 14.0 * k, Family::Sans, 0.8 * k, HAlign::Center);
    }

    // The song playing: a frosted card near the bottom.
    if let Some(song) = &v.song {
        let (cw, chh) = (px(440.0), px(88.0));
        let card = Rect::new(cx - cw / 2, h - px(150.0), cw, chh);
        glass(&mut items, card, px(20.0) as f32, k);
        rims.push((card, px(20.0) as f32, None));
        let a = px(60.0);
        let art = Rect::new(card.x + px(14.0), card.y + (chh - a) / 2, a, a);
        match song.art {
            Some((px_art, _)) => items.push(Item::Image { rect: art, radius: 10.0 * k, px: px_art.clone() }),
            None => {
                items.push(Item::Panel { rect: art, style: Style::default().bg([255, 255, 255, 18]).radius(10.0 * k), tag: None });
                let ns = a / 3;
                items.push(Item::Icon { rect: Rect::new(art.x + (a - ns) / 2, art.y + (a - ns) / 2, ns, ns), icon: Icon::Notes, color: soft(N::fg(), 0.5) });
            }
        }
        let tx = art.right() + px(14.0);
        let tw = card.right().saturating_sub(tx + px(130.0));
        text(&mut items, Rect::new(tx, card.y + px(20.0), tw, px(24.0)), song.title, N::fg(), 15.0 * k, Family::Sans, 0.0, HAlign::Left);
        text(&mut items, Rect::new(tx, card.y + px(44.0), tw, px(22.0)), song.artist, soft(N::fg(), 0.55), 13.0 * k, Family::Sans, 0.0, HAlign::Left);
        // Controls: ⏮ ⏯ ⏭ at the card's right.
        let s = px(18.0);
        let gap = px(16.0);
        let mut x = card.right() - px(18.0) - 3 * s - 2 * gap;
        let y = card.y + (chh - s) / 2;
        for (hit, icon) in [(Hit::Prev, Icon::Prev), (Hit::PlayPause, if song.playing { Icon::Pause } else { Icon::Play }), (Hit::Next, Icon::Next)] {
            let c = if v.hover == Some(hit) || hit == Hit::PlayPause { N::fg() } else { soft(N::fg(), 0.6) };
            items.push(Item::Icon { rect: Rect::new(x, y, s, s), icon, color: c });
            hits.push((Rect::new(x.saturating_sub(gap / 2), card.y, s + gap, chh), hit));
            x += s + gap;
        }
    }

    // The boot lock's compositor switches, stacked at the bottom right.
    for (at, label) in v.sessions.iter().enumerate() {
        let (bw, bh) = (px(210.0), px(40.0));
        let below = (v.sessions.len() - 1 - at) as u32 * (bh + px(12.0));
        let r = Rect::new(w - bw - px(32.0), h - bh - px(32.0) - below, bw, bh);
        let hit = Hit::Session(at as u8);
        glass(&mut items, r, bh as f32 / 2.0, k);
        rims.push((r, bh as f32 / 2.0, (v.hover == Some(hit)).then(|| soft(N::accent(), 0.8))));
        text(&mut items, r, label, soft(N::fg(), 0.8), 13.0 * k, Family::Sans, 0.5 * k, HAlign::Center);
        hits.push((r, hit));
    }
    crate::ui::scene::CpuRenderer::new(fonts).render(&items, b);
    // The border everything has, or where that is off a thin line of light.
    let light = [255, 255, 255, 32];
    let line = N::border::line().unwrap_or(Line { from: light, to: light, width: 1.2 * k });
    for (r, radius, told) in rims {
        let line = told.map_or(line, |c| Line { from: c, to: c, ..line });
        crate::ui::render::deco::ring(b, r, radius, line);
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel in the middle of the password pill's upper edge.
    fn edge(status: Status) -> [u32; 3] {
        let (w, h) = (1920, 1080);
        let v = View { main: true, clock: "12:00", date: "FRIDAY", typed: 0, status, caps: false, shake: 0.0, song: None, sessions: &["Switch to niri"], hover: None };
        let mut px = vec![0u32; (w * h) as usize];
        let hits = frame(&mut Buf::new(&mut px, w, h, w), &vec![0xff000000; (w * h) as usize], w, h, &v, &crate::widgets::tests::fonts());
        assert_eq!(hits.len(), 1);
        let p = px[((h as f32 * 0.56) as u32 * w + w / 2) as usize];
        [p >> 16 & 255, p >> 8 & 255, p & 255]
    }

    #[test]
    fn the_password_s_edge_is_the_border_and_red_after_a_wrong_one() {
        let [r, g, b] = edge(Status::Idle);
        assert!(r > 0 && r.abs_diff(g) < 24 && g.abs_diff(b) < 24, "{r} {g} {b}");
        let [r, g, b] = edge(Status::Wrong);
        assert!(r > 150 && r > g + 60 && r > b + 60, "{r} {g} {b}");
    }
}
