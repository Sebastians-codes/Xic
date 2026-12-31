//! Disk use: what takes the room below a folder, as rings and as a list.
//!
//! The chart knows names and sizes, not files: [`Piece`] is all it is given.

mod arcs;
mod glide;
mod graph;
mod ink;
mod middle;
mod paint;
mod saved;
mod scan;
mod treemap;
mod view;
mod web;

pub use arcs::{Arc, Cut, LEVELS, Piece, lay, under};
pub use paint::{Dial, Slice, Window, paint};
pub use saved::Saved;
pub use scan::Scan;
pub use treemap::squarify;
pub use view::{DEPTH, Rested, Source, UsageEvent, UsageView};
