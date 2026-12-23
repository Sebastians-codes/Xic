//! What the preview adds to its monitor's picture: the window drawn small as
//! on Alt+Tab's cards, and its title on the overview's strip.

use layout::Rect;

use super::Desktop;
use crate::desktop::overview_titles::{INSET, NARROWEST, strip};
use crate::desktop::switcher::cards::TITLE;
use crate::desktop::switching::shown::edge;
use crate::render::scene::{self, Element, Plane};
use crate::server::{CardsInfo, WindowRef};

impl Desktop {
    /// Where the preview's title goes, at a place on its monitor. None while
    /// it is dragged, or the shell's titles are on cards or an overview.
    pub(in crate::desktop) fn pin_strip(&self) -> Option<(u32, Rect)> {
        if self.pin.pointer.dragging() || self.shown.any() || self.overview_has_titles() {
            return None;
        }
        let (number, rect) = self.pin_rect()?;
        let origin = self.monitors.get(number)?.origin();
        let strip = Rect::new(
            rect.loc.x - origin.x + INSET,
            rect.bottom() - origin.y - TITLE - INSET,
            rect.size.w - 2 * INSET,
            TITLE,
        );
        (strip.size.w >= NARROWEST).then_some((number, strip))
    }

    /// Tells the shell where the preview's title goes, if nothing else has
    /// its titles.
    pub(in crate::desktop) fn write_pin_title(&self, into: &mut CardsInfo) {
        let Some((number, strip)) = self.pin_strip() else {
            return;
        };
        let (Some(monitor), Some(pinned)) = (self.monitors.get(number), self.pin.on) else {
            return;
        };
        into.output.push_str(monitor.connector());
        into.titles.push((self.number_of(pinned.window), strip));
        into.overview = true;
    }

    /// Adds the preview to the picture of monitor `number`, at `at` of its
    /// elements: over the windows and the bars, under what comes after.
    pub(in crate::desktop) fn draw_pin(
        &self,
        number: u32,
        out: &mut Vec<Element>,
        at: usize,
        contents: &mut impl FnMut(WindowRef, Rect, bool, &mut Vec<Element>),
        layers: &mut impl FnMut(Plane, &mut Vec<Element>),
    ) {
        let found = self.pin_rect().filter(|p| p.0 == number);
        let (Some((_, mut rect)), Some(pinned)) = (found, self.pin.on) else {
            return;
        };
        let Some(monitor) = self.monitors.get(number) else {
            return;
        };
        let origin = monitor.origin();
        (rect.loc.x, rect.loc.y) = (rect.loc.x - origin.x, rect.loc.y - origin.y);
        let from = out.len();
        out.extend(scene::shadow(&self.look, rect, 1.0));
        let picture = self.draw_small(pinned.window, pinned.size, rect, out, contents);
        out.push(edge(picture));
        if let Some((_, at)) = self.pin_strip() {
            let ground = out.len();
            out.push(strip(at));
            let titles = out.len();
            layers(Plane::Titles, out);
            scene::shift(&mut out[titles..], origin);
            keep_within(out, titles, at);
            // No ground where the shell shows nothing.
            if out.len() == titles {
                out.truncate(ground);
            }
        }
        let added = out.len() - from;
        out[at.min(from)..].rotate_right(added);
    }
}

/// Cuts the elements from `from` on to `strip`, and drops those outside it:
/// the shell's titles of cards or an overview that have gone, until it draws
/// again, are not the preview's.
fn keep_within(out: &mut Vec<Element>, from: usize, strip: Rect) {
    let mut kept = from;
    for i in from..out.len() {
        let e = &mut out[i];
        e.clip = Some(e.clip.map_or(strip, |c| scene::intersection(c, strip)));
        let area = e.bounds();
        if area.size.w > 0 && area.size.h > 0 {
            out.swap(kept, i);
            kept += 1;
        }
    }
    out.truncate(kept);
}
