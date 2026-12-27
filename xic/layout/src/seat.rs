//! Where a window had its place, as something to be written down and given
//! back: a layout says it of every window, and a window opened with one goes
//! to where it was among those that are there already.
//!
//! What is given back may be old or damaged, so every number is brought
//! within bounds here.

use crate::actions::Fill;
use crate::column::{FULL, Width};
use crate::floating::{Spot, bounded};
use crate::geom::{Point, Size};
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::workspace::Workspace;

/// Where a float lay, relative to a work area of size `area`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lying {
    pub at: Point,
    pub size: Size,
    pub area: Size,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stand {
    Tiled {
        column: usize,
        row: usize,
        width: Width,
        pinned: bool,
        /// Its share of the height, relative to the others'; `None` if it
        /// has none of its own.
        share: Option<f64>,
    },
    Floating {
        /// How many floats of its workspace lay beneath it.
        rank: usize,
        lying: Lying,
        /// What it took of the screen, put against an edge.
        fill: Option<Fill>,
        /// It is of the scratchpad, in sight.
        scratched: bool,
    },
    /// Hidden in the scratchpad, after `rank` others.
    Scratchpad { rank: usize, lying: Lying },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seat {
    /// Means nothing for a window hidden in the scratchpad.
    pub workspace: WorkspaceId,
    pub stand: Stand,
    pub fullscreen: bool,
    /// It had the focus of its workspace, or is to have it.
    pub focused: bool,
}

impl Lying {
    pub(crate) fn of(spot: &Spot) -> Self {
        Lying {
            at: spot.at,
            size: spot.size,
            area: spot.area,
        }
    }

    pub(crate) fn spot(self) -> Spot {
        let positive = |s: Size| {
            bounded(Size {
                w: s.w.max(1),
                h: s.h.max(1),
            })
        };
        Spot::on(self.at, positive(self.size), positive(self.area))
    }
}

/// A width a column can have.
pub(crate) fn sound_width(width: Width, least: f64) -> Width {
    match width {
        Width::User(share) if share.is_finite() => Width::User(share.clamp(least, FULL)),
        _ => Width::Auto,
    }
}

/// A share of the height that others can be compared with.
pub(crate) fn sound_share(share: f64) -> Option<f64> {
    (share.is_finite() && share > 0.0).then(|| share.clamp(1e-3, 1e6))
}

impl Layout {
    /// The place of every window, by workspace; then what those minimized come
    /// back to, and those of the scratchpad last.
    pub fn seats(&self) -> impl Iterator<Item = (WindowId, Seat)> {
        let strips = self.workspaces.iter().enumerate();
        let placed = strips.flat_map(move |(at, strip)| {
            let tiled = strip
                .columns
                .iter()
                .enumerate()
                .flat_map(move |(c, column)| {
                    let rows = column.windows.iter().enumerate();
                    rows.map(move |(row, &w)| (w, self.tiled_stand(w, (c, row), strip)))
                });
            let floats = strip.floating.iter().enumerate();
            let floats = floats.filter_map(|(rank, &w)| Some((w, self.float_stand(w, rank)?)));
            tiled.chain(floats).map(move |(window, stand)| {
                let seat = Seat {
                    workspace: WorkspaceId(at),
                    stand,
                    fullscreen: covers(strip, window),
                    focused: strip.focused_window() == Some(window),
                };
                (window, seat)
            })
        });
        let hidden = self.scratch.iter().enumerate().filter_map(|(rank, &w)| {
            let lying = Lying::of(self.windows.get(w)?.spot.as_ref()?);
            let seat = Seat {
                workspace: WorkspaceId(0),
                stand: Stand::Scratchpad { rank, lying },
                fullscreen: false,
                focused: false,
            };
            Some((w, seat))
        });
        let minimized = self.minimized.iter().filter_map(|m| {
            let seat = Seat {
                workspace: m.workspace,
                stand: self.minimized_stand(m)?,
                fullscreen: false,
                focused: false,
            };
            Some((m.window, seat))
        });
        placed.chain(minimized).chain(hidden)
    }

    /// A window that floated until it went fullscreen is a float.
    fn tiled_stand(&self, window: WindowId, (c, row): (usize, usize), strip: &Workspace) -> Stand {
        let column = &strip.columns[c];
        let state = self.windows.get(window);
        let floated = state.is_some_and(|s| column.fullscreen && s.from_float);
        if let Some(stand) = floated
            .then(|| self.float_stand(window, strip.floating.len()))
            .flatten()
        {
            return stand;
        }
        Stand::Tiled {
            column: c,
            row,
            width: column.width,
            pinned: column.pinned,
            share: column.heights.iter().find(|h| h.0 == window).map(|h| h.1),
        }
    }

    fn float_stand(&self, window: WindowId, rank: usize) -> Option<Stand> {
        let state = self.windows.get(window)?;
        Some(Stand::Floating {
            rank,
            lying: Lying::of(state.spot.as_ref()?),
            fill: state.fill,
            scratched: state.scratched,
        })
    }
}

fn covers(strip: &Workspace, window: WindowId) -> bool {
    let mut full = strip.columns.iter().filter(|c| c.fullscreen);
    full.any(|c| c.windows.contains(&window))
}
