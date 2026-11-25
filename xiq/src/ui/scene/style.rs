//! Style + geometry vocabulary shared by the scene graph and renderers.

use crate::ui::render::fb::Rect;
use crate::config::Rgba;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub w: u32,
    pub h: u32,
}

impl Size {
    pub const fn new(w: u32, h: u32) -> Self {
        Self { w, h }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Insets {
    pub l: u32,
    pub r: u32,
    pub t: u32,
    pub b: u32,
}

impl Insets {
    pub const fn xh(x: u32, y: u32) -> Self {
        Self { l: x, r: x, t: y, b: y }
    }
}

/// Visual styling for a panel: an optional fill and a corner radius.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Style {
    pub bg: Option<Rgba>,
    pub radius: f32,
}

impl Style {
    pub fn bg(mut self, c: Rgba) -> Self {
        self.bg = Some(c);
        self
    }
    pub fn radius(mut self, r: f32) -> Self {
        self.radius = r;
        self
    }
}

/// Main-axis alignment for a row/column.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Inset a rect by the given margins.
pub fn inset(r: Rect, m: &Insets) -> Rect {
    Rect::new(
        r.x + m.l,
        r.y + m.t,
        r.w.saturating_sub(m.l + m.r),
        r.h.saturating_sub(m.t + m.b),
    )
}
