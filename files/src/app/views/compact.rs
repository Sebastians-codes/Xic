//! The names of a folder in columns filled downwards, scrolling sideways by whole columns.

use std::ops::Range;

use qxtui::core::View;
use qxtui::core::canvas::Canvas;
use qxtui::render::{Style, width};
use qxtui::widgets::vscroll::{Scroll, Track};
use qxtui::{Rect, Size};

use super::super::model::Listing;
use super::super::paint::ink;
use super::columns::{self, Shows};
use super::{Files, Flow, Shape, Under};
use crate::settings::Rows;

/// What a column holds beside the name: the sign before it, and air at both ends.
const BESIDE: i32 = 6;
/// The cells of a column before the columns are spread over the pane. A longer name is cut.
const WIDE: std::ops::RangeInclusive<i32> = 14..=44;

/// How the entries of `listing` lie in a pane of this size: as many columns as its longest name
/// leaves room for, none of them cut off at the side.
pub fn flow(listing: &Listing, size: Size, rows: Rows) -> Shape {
    let least = (listing.longest() + BESIDE).clamp(*WIDE.start(), *WIDE.end());
    let columns = (size.w / least).max(1);
    let wide = (size.w / columns).max(2);
    // what a group is called stands over its first column
    let grouped = listing.shown.as_ref().is_some_and(|shown| shown.sections().len() > 0);
    let head = i32::from(grouped);
    let step = if rows == Rows::Roomy { 2 } else { 1 };
    Shape {
        head,
        left: 0,
        pitch: Size::new(wide, step),
        gap: Size::new(1, 0),
        across: ((bar(size.h) - head) / step).max(1) as usize,
        heading: 0,
        sideways: Some(columns * wide),
    }
}

/// The row of the scrollbar in a pane of this height.
pub fn bar(height: i32) -> i32 {
    height - 1
}

pub fn paint(
    cx: &View<'_, Files>,
    canvas: &mut Canvas<'_>,
    flow: &Flow,
    shown: Range<usize>,
    under: Under,
) {
    let seen = cx.app.seen();
    let (listing, calm) = (seen.listing, seen.calm);
    let Some(list) = &listing.shown else { return };
    for at in shown.clone() {
        let Some(entry) = list.get(at) else { break };
        let shows = Shows {
            lit: listing.is_selected(at),
            cursor: listing.cursor_row() == Some(at),
            hover: under.hover == Some(at),
            into: under.into == Some(at),
            calm,
            leads: false,
        };
        let name = cx.app.name_of(&entry);
        columns::row(cx, canvas, flow.rect(at, listing.offset), list, (&entry, &name), shows);
    }
    headings(cx, canvas, flow, shown);
}

/// Names the groups over their columns. The first in view is named wherever it began.
fn headings(cx: &View<'_, Files>, canvas: &mut Canvas<'_>, flow: &Flow, shown: Range<usize>) {
    let listing = cx.app.seen().listing;
    let Some(list) = &listing.shown else { return };
    let theme = canvas.theme();
    let sections: Vec<_> = list.sections().collect();
    let x_of = |at: usize| flow.rect(at, listing.offset).x;
    for (index, (start, name)) in sections.iter().enumerate() {
        let end = sections.get(index + 1).map_or(list.len(), |next| next.0);
        if *start >= shown.end || end <= shown.start {
            continue;
        }
        let x = x_of((*start).max(shown.start)) + 1;
        let next = if end < shown.end { x_of(end) } else { canvas.width() };
        let wrote = canvas.text_fit(x, 0, next - x - 1, name, ink(theme.text, theme.panel_bg));
        canvas.style(x, 0, wrote, Style::BOLD);
        let count = (end - start).to_string();
        if x + wrote + 2 + width::of_text(&count) < next {
            canvas.text(x + wrote + 2, 0, &count, ink(theme.dim, theme.panel_bg));
        }
    }
}

/// The scrollbar, along the bottom.
pub fn draw_bar(canvas: &mut Canvas<'_>, view: Scroll) {
    if view.total <= view.visible {
        return;
    }
    let theme = canvas.theme();
    let (y, wide) = (bar(canvas.height()), canvas.width());
    let (from, long) = Track { top: 0, height: wide }.thumb(view);
    let line = |cells: i32, sign: &str| sign.repeat(cells.max(0) as usize);
    canvas.text(0, y, &line(wide, "─"), ink(theme.faint, theme.panel_bg));
    canvas.text(from, y, &line(long, "━"), ink(theme.dim, theme.panel_bg));
}

/// The cells of the pane along which the bar runs, for a pane at `rect`.
pub fn track(rect: Rect) -> Track {
    Track { top: rect.x, height: rect.w }
}
