//! The folder as one row of thumbnails under one large preview of the file under the cursor.
//! The row scrolls sideways; the preview is a child of the pane, laid over its top.

use std::ops::Range;

use qxtui::Size;
use qxtui::core::View;
use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::render::Style;

use super::super::paint::{calm_colors, ink, row_colors, solid, target_colors};
use super::{Files, Flow, Shape, Under, grid, pale};
use crate::settings::{GridSize, Rows};

/// The columns of a name in a strip that has no room for pictures.
const NAME: i32 = 16;
/// From these heights on the strip has pictures of this size.
const SMALL_FROM: i32 = 26;
const TINY_FROM: i32 = 14;
/// Lower than this the preview shows nothing, and the strip is all there is.
const LEAST_LARGE: i32 = 3;

/// The strip in a pane of some size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    /// The size of its tiles; names alone where there is none.
    pub tile: Option<GridSize>,
    /// The row it begins on.
    pub top: i32,
    /// The columns of it that are in view.
    wide: i32,
}

impl Strip {
    pub fn in_size(size: Size) -> Strip {
        let tile = match size.h {
            h if h >= SMALL_FROM => Some(GridSize::Small),
            h if h >= TINY_FROM => Some(GridSize::Tiny),
            _ => None,
        };
        let rows = tile.map_or(1, |tile| grid::art(tile).h + 1);
        Strip { tile, top: (size.h - rows).max(0), wide: (size.w - 2).max(1) }
    }

    /// The rows of the preview over the strip, a rule between them; none where it has no room.
    pub fn large(self) -> Option<i32> {
        Some(self.top - 1).filter(|&rows| rows >= LEAST_LARGE)
    }

    pub fn shape(self, rows: Rows) -> Shape {
        let beside = grid::gap(rows).w;
        let (w, h) = self.tile.map_or((NAME, 1), |tile| {
            let art = grid::art(tile);
            (art.w + 2, art.h + 1)
        });
        Shape {
            head: self.top,
            left: 1,
            pitch: Size::new(w + beside, h),
            gap: Size::new(beside, 0),
            across: 1,
            heading: 1,
            sideways: Some(self.wide),
        }
    }
}

pub fn paint(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    strip: Strip,
    flow: &Flow,
    shown: Range<usize>,
    under: Under,
) {
    let theme = canvas.theme();
    if strip.large().is_some() {
        let rule = "─".repeat(canvas.width().max(0) as usize);
        canvas.text(0, strip.top - 1, &rule, ink(theme.faint, theme.panel_bg));
    }
    match strip.tile {
        Some(tile) => grid::paint(cx, canvas, tile, flow, shown, (under, false)),
        None => names(cx, canvas, flow, shown, under),
    }
}

fn names(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    flow: &Flow,
    shown: Range<usize>,
    under: Under,
) {
    let theme = canvas.theme();
    let (listing, calm) = (cx.app.seen().listing, cx.app.seen().calm);
    for at in shown {
        let Some(entry) = listing.entry(at) else { continue };
        let tile = flow.rect(at, listing.offset);
        let cursor = listing.cursor_row() == Some(at);
        let lit = listing.is_selected(at);
        let (into, hovered) = (under.into == Some(at), under.hover == Some(at));
        let pale = pale(cx.app, &entry);
        let (mut fg, mut bg) = row_colors(canvas, lit);
        if canvas.has_shapes() {
            bg = solid(theme).mix(theme.accent, if lit { 0.22 } else { 0.1 });
        }
        if calm && lit {
            bg = calm_colors(canvas).1;
        }
        let marked = lit || hovered || into;
        if marked {
            let state = PartState { focus: !calm, hover: !lit, ..PartState::default() };
            canvas.part(Part::Row(bg), tile, state);
            canvas.fill_rect(tile, bg);
        }
        if into {
            (fg, bg) = target_colors(theme);
        }
        if pale {
            fg = theme.dim;
        }
        let ground = if marked { bg } else { theme.panel_bg };
        let name = grid::middle(&cx.app.name_of(&entry), tile.w - 2);
        canvas.text(tile.x + 1, tile.y, &name, ink(fg, ground));
        if cursor && !calm {
            canvas.style(tile.x + 1, tile.y, tile.w - 2, Style::BOLD | Style::UNDERLINE);
        }
    }
}
