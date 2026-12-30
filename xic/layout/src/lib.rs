//! xic's layout: monitors, fixed workspaces, each a horizontal strip of
//! columns with windows stacked in them. Pure: actions change the state and
//! report what the shell must do as [`Effect`]s. No I/O, no clock.
#![deny(unsafe_code)]

mod actions;
mod anim;
mod arrange;
mod column;
mod config;
mod dump;
mod effects;
mod floating;
mod free;
mod geom;
mod gesture;
mod handle;
mod held;
mod invariants;
mod model;
mod monitor;
mod motion;
mod overview;
pub mod rng;
mod seat;
mod strip;
mod view;
mod workspace;
mod zoom;

pub use actions::{Action, Change, Dest, Fill, Horizontal, Opening, Place, Vertical};
pub use arrange::{Placement, Sight};
pub use column::{Column, Width};
pub use config::{Config, Tune, WorkspaceDecl};
pub use effects::Effect;
pub use geom::{Logical, Point, Rect, Size};
pub use gesture::Swipe;
pub use handle::{Handle, Slots};
pub use invariants::Violation;
pub use model::{Layout, WindowId, WorkspaceId};
pub use monitor::{MonitorId, MonitorInfo, MonitorKey, MonitorName};
pub use seat::{Lying, Seat, Stand};
pub use view::ViewMode;
pub use workspace::Workspace;
pub use zoom::Zoom;

#[cfg(test)]
mod tests;
