//! What the shell's bar and dock leave of a monitor. Neither need keep a zone
//! from the windows, so it is told by what takes the pointer: they take it
//! where they show, and hidden, only in a thin strip at the screen's edge.

use layout::Rect;

use super::arrange::Item;
use super::arrange::{BOTTOM, LEFT, TOP};
use super::screen::Key;
use crate::server::Server;
use crate::surface::region::{self, Region};

/// No deeper than this from the edge is a hidden one's strip.
const STRIP: i32 = 8;

/// Whether a layer surface of this namespace is the shell's bar or dock.
pub(super) fn takes_room(namespace: &str) -> bool {
    matches!(namespace, "xiq" | "xiq-dock")
}

impl Server {
    /// The part of the monitor on `connector` clear of what keeps a zone from
    /// the windows and of what the bar and dock show now. One a fullscreen
    /// window hides counts: the overview shows it again.
    pub fn overview_room(&self, connector: &str) -> Option<Rect> {
        let mut outputs = self.shared.outputs.iter();
        let output = outputs.find(|o| o.info.name == connector)?;
        let layers = &self.shared.layers;
        let mut usable = layers.usable.iter();
        let usable = usable.find(|u| u.0 == output.global)?.1;
        let whole = output.info.bounds();
        let (mut left, mut top) = (usable.loc.x, usable.loc.y);
        let (mut right, mut bottom) = (usable.right(), usable.bottom());
        let here = layers.list.iter();
        for item in here.filter(|i| i.key.output == output.global && i.key.room && i.mapped) {
            let Some((edge, shown)) = item.wanted.edge().zip(self.takes_pointer(item)) else {
                continue;
            };
            let (depth, side) = match edge {
                TOP => (shown.bottom() - whole.loc.y, whole.size.h),
                BOTTOM => (whole.bottom() - shown.loc.y, whole.size.h),
                LEFT => (shown.right() - whole.loc.x, whole.size.w),
                _ => (whole.right() - shown.loc.x, whole.size.w),
            };
            if depth <= STRIP {
                continue;
            }
            let depth = depth.min(side / 4);
            match edge {
                TOP => top = top.max(whole.loc.y + depth),
                BOTTOM => bottom = bottom.min(whole.bottom() - depth),
                LEFT => left = left.max(whole.loc.x + depth),
                _ => right = right.min(whole.right() - depth),
            }
        }
        Some(Rect::new(left, top, right - left, bottom - top))
    }

    /// The rectangle around where a layer surface takes the pointer.
    fn takes_pointer(&self, item: &Item<Key>) -> Option<Rect> {
        let client = self.client(item.key.client)?;
        let surface = client.resources.surfaces.get(item.key.surface)?;
        let (w, h) = surface.current.size()?;
        let (x, y) = self.layer_origin(item)?;
        let taken = around(&surface.current.input, region::Rect::new(0, 0, w, h))?;
        Some(Rect::new(
            x + taken.x,
            y + taken.y,
            taken.width,
            taken.height,
        ))
    }
}

fn around(input: &Region, whole: region::Rect) -> Option<region::Rect> {
    if input.everything {
        return Some(whole);
    }
    let mut pieces = Vec::new();
    input.pieces(&mut pieces);
    let all = pieces.into_iter().reduce(|all, r| all.union(&r))?;
    all.overlap(&whole)
}
