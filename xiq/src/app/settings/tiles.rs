//! A choice of looks: a small picture of each, its name under it, the chosen
//! one with a ring.

use super::*;

const APART: u32 = 10;
/// Between them and the row over them.
const OVER: u32 = 6;
const NAME_H: u32 = 24;

/// What a picture shows, in shares of a screen 100 wide and 50 high: left,
/// top, width, height, and how round.
pub type Piece = (f32, f32, f32, f32, f32);

pub enum Picture<'a> {
    Pieces(&'a [Piece]),
    /// Pixels, and how many are in a row and how many rows.
    Shot(std::sync::Arc<Vec<u32>>, (u32, u32)),
    /// Drawn as it is, from the picture's left top corner.
    Items(Vec<Item>),
}

/// How wide each is where so many are in a row, and how high its picture.
pub const fn size(across: usize) -> (u32, u32) {
    let w = (X1 - X0 - APART * (across as u32 - 1)) / across as u32;
    (w, if across > 4 { 50 } else { 64 })
}

/// How high the pictures of `n` looks are together.
pub const fn height(n: usize, across: usize) -> u32 {
    OVER + n.div_ceil(across) as u32 * (size(across).1 + NAME_H + APART)
}

impl Ctx<'_> {
    /// Pictures to choose one of from, so many in a row; `on` is the one in use.
    pub fn tiles(&mut self, across: usize, looks: &[(&str, Picture)], on: usize, act: &dyn Fn(u8) -> Act) {
        let (w, h) = size(across);
        for (k, (name, picture)) in looks.iter().enumerate() {
            let x = self.x0 + (k % across) as u32 * (w + APART);
            let y = (self.y + OVER as i32) + (k / across) as i32 * (h + NAME_H + APART) as i32;
            let Some(whole) = self.vr(x, y, w, h + NAME_H) else { continue };
            let t = act(k as u8).target();
            self.hit(whole, t);
            // (Its place without what is scrolled past the top, so that the
            // picture isn't squeezed there; the render cuts it off.)
            let at = |v: f32| (y as f32 + v).max(0.0);
            let screen = Rect::new(x, at(0.0) as u32, w, (at(h as f32) - at(0.0)) as u32);
            if on == k {
                let ring = Rect::new(screen.x - 3, screen.y.saturating_sub(3), screen.w + 6, screen.h + 6);
                self.items.push(Item::Panel { rect: ring, style: Style::default().bg(N::accent()).radius(12.0), tag: None });
            }
            let bg = if self.hover == Some(t) { N::track() } else { N::field_tint() };
            for bg in [N::solid(N::menu_bg()), bg] {
                self.items.push(Item::Panel { rect: screen, style: Style::default().bg(bg).radius(9.0), tag: None });
            }
            match picture {
                Picture::Pieces(pieces) => {
                    let (sx, sy) = (w as f32 / 100.0, h as f32 / 50.0);
                    let color = if on == k { N::accent() } else { N::dim() };
                    for (px, py, pw, ph, round) in pieces.iter() {
                        let (top, bottom) = (at(py * sy), at((py + ph) * sy));
                        if bottom - top >= 1.0 {
                            let top_radius = if *py > 0.0 { *round } else { 0.0 };
                            self.items.push(Item::Card { x: x as f32 + px * sx, y: top, w: pw * sx, h: bottom - top, fillet: 0.0, top_radius, radius: *round, color });
                        }
                    }
                }
                // (Not while its top is off the panel, where nothing can be.)
                Picture::Items(items) => {
                    let mut items = items.clone();
                    if y >= 0 {
                        crate::ui::scene::translate_items(&mut items, x, y as u32);
                        self.items.extend(items);
                    }
                }
                // (Cut at its middle where it is scrolled off the top.)
                Picture::Shot(px, (sw, sh)) => {
                    self.items.push(Item::Cover { rect: screen, radius: 9.0, sw: *sw, sh: *sh, px: px.clone(), dim: 0.0, there: 1.0, fade: None });
                }
            }
            let ink = if on == k { N::fg() } else { N::dim() };
            if let Some(r) = self.vr(x, y + h as i32 + 2, w, NAME_H - 2) {
                self.text(r, name, ink, 12.0, 0.0, HAlign::Center);
            }
        }
        self.y += height(looks.len(), across) as i32;
    }
}
