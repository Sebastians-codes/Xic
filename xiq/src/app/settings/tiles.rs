//! A choice of looks: a small picture of each, its name under it, the chosen
//! one with a ring.

use super::*;

const ACROSS: usize = 4;
const APART: u32 = 8;
const PICTURE_H: u32 = 58;
const NAME_H: u32 = 22;
const TILE_H: u32 = PICTURE_H + NAME_H;

/// What a picture shows, in shares of a screen 100 wide and 50 high: left,
/// top, width, height, and how round.
pub type Piece = (f32, f32, f32, f32, f32);

/// How high the pictures of `n` looks are together.
pub const fn height(n: usize) -> u32 {
    n.div_ceil(ACROSS) as u32 * (TILE_H + APART)
}

impl Ctx<'_> {
    /// Pictures to choose one of from; `on` is the one in use.
    pub fn tiles(&mut self, looks: &[(&str, &[Piece])], on: usize, act: &dyn Fn(u8) -> Act) {
        let w = (self.x1 - self.x0 - APART * (ACROSS as u32 - 1)) / ACROSS as u32;
        for (k, (name, pieces)) in looks.iter().enumerate() {
            let x = self.x0 + (k % ACROSS) as u32 * (w + APART);
            let y = self.y + (k / ACROSS) as i32 * (TILE_H + APART) as i32;
            let Some(whole) = self.vr(x, y, w, TILE_H) else { continue };
            let t = act(k as u8).target();
            let area = self.hr(whole);
            self.hits.push(Hit { area, track: area, target: t });
            // (Its place without what is scrolled past the top, so that the
            // picture isn't squeezed there; the render cuts it off.)
            let at = |v: f32| (y as f32 + v).max(0.0);
            let screen = Rect::new(x, at(0.0) as u32, w, (at(PICTURE_H as f32) - at(0.0)) as u32);
            if on == k {
                let ring = Rect::new(screen.x.saturating_sub(2), screen.y.saturating_sub(2), screen.w + 4, screen.h + 4);
                self.items.push(Item::Panel { rect: ring, style: Style::default().bg(N::accent()).radius(10.0), tag: None });
            }
            let bg = if self.hover == Some(t) { N::track() } else { N::field_tint() };
            for bg in [N::menu_bg(), bg] {
                self.items.push(Item::Panel { rect: screen, style: Style::default().bg(bg).radius(8.0), tag: None });
            }
            let (sx, sy) = (w as f32 / 100.0, PICTURE_H as f32 / 50.0);
            let ink = if on == k { N::accent() } else { N::dim() };
            for (px, py, pw, ph, round) in pieces.iter() {
                let (top, bottom) = (at(py * sy), at((py + ph) * sy));
                if bottom - top < 1.0 {
                    continue;
                }
                self.items.push(Item::Card {
                    x: x as f32 + px * sx,
                    y: top,
                    w: pw * sx,
                    h: bottom - top,
                    fillet: 0.0,
                    top_radius: if *py > 0.0 { *round } else { 0.0 },
                    radius: *round,
                    color: ink,
                });
            }
            let ink = if on == k { N::fg() } else { N::dim() };
            if let Some(r) = self.vr(x, y + PICTURE_H as i32, w, NAME_H) {
                self.text(r, name, ink, 12.0, 0.0, HAlign::Center);
            }
        }
        self.y += height(looks.len()) as i32;
    }
}
