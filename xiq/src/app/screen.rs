//! The width of each output, which the bar, its panels and everything placed
//! by it are laid out on: measured from the bar while it spans the output.

use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;

use super::scale::STYLE_NOTCH;
use super::*;

/// What of the notch bar's width tells how wide its output is: while it is
/// as narrow as the notch, nothing does.
#[derive(Clone, Copy, Default)]
pub(crate) struct Measure {
    /// The width last asked for the notch, in pixels.
    notch_px: Option<u32>,
    /// The bar was asked to span the output again; a configure of this width
    /// is still one for the notch.
    awaiting: Option<u32>,
}

impl Out {
    /// The bar was configured `width` pixels wide.
    pub(crate) fn bar_configured(&mut self, width: u32) {
        // One at the screen's side is as wide as itself.
        if self.bar_edge.vertical() {
            return;
        }
        // The notch bar spans it before it is first measured, and when asked
        // to again.
        let asked = self.screen_px == 0 && !self.sized || self.measuring();
        let spans = self.bar_style != STYLE_NOTCH || asked;
        if width == 0 || !spans || self.measure.awaiting == Some(width) {
            return;
        }
        self.measure.awaiting = None;
        self.spans(width);
    }

    /// The compositor says how large the output is. Only a bar at its side goes
    /// by that: the others are told of a change by their own surface.
    pub(crate) fn is_large(&mut self, (width, _): (u32, u32)) {
        if self.bar_edge.vertical() && width > 0 {
            self.spans(width);
        }
    }

    fn spans(&mut self, width: u32) {
        if width == self.screen_px {
            return;
        }
        self.screen_px = width;
        self.screen_w = (width as f32 / self.ui_scale()).round() as u32;
        self.place_anew();
    }

    /// The bar was asked to be as narrow as its notch, `width` wide.
    pub(crate) fn shrunk(&mut self, width: u32) {
        self.measure.notch_px = Some(up(width, self.ui_scale()));
        self.sized = true;
    }

    /// The bar is spanning the output again, and not yet configured to: it is
    /// not to be shrunk to a width that may no longer be right.
    pub(crate) fn measuring(&self) -> bool {
        self.measure.awaiting.is_some()
    }

    /// The output says it changed, in a way that may or may not be its width:
    /// the notch bar is to span it again and tell. Its mode and whole scale
    /// do not give the width where scales are fractions.
    pub(crate) fn output_changed(&mut self) {
        if self.screen_w == 0 {
            return;
        }
        if self.bar_style == STYLE_NOTCH && self.sized {
            // A notch as wide as the output could not be told from it.
            let notch = self.measure.notch_px.filter(|&n| n < self.screen_px);
            self.measure.awaiting = Some(notch.unwrap_or(0));
            self.sized = false;
            if let Some(layer) = &self.bar.layer {
                layer.set_anchor(Anchor::Top | Anchor::Left | Anchor::Right);
                layer.set_size(0, up(self.surface_h(), self.ui_scale()));
            }
            if let Some(surface) = &self.bar.surface {
                surface.commit();
            }
        }
        self.dirty_all();
    }

    /// Forgets where things were put by the width before: they are placed,
    /// sized and drawn again.
    fn place_anew(&mut self) {
        for (k, d) in self.drops.iter_mut().enumerate() {
            if k != Kind::Wall.drop_idx() {
                (d.geom, d.pos, d.stand) = (None, None, None);
                d.surf.prev_items.clear();
            }
        }
        (self.carousel_geom, self.launcher_geom, self.dock.told) = (None, None, None);
        self.np_zone = None;
        self.hits.clear();
        self.bar.prev_items.clear();
        // Everything placed by the screen width can show now (widgets skip a
        // monitor until it's known).
        self.dirty_all();
    }
}

#[cfg(test)]
mod tests;
