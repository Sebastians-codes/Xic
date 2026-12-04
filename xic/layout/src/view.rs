//! The strip's horizontal geometry and where the view sits on it: column
//! positions and the target offset. The spring that animates it comes later.

use crate::column::Column;
use crate::config::Config;
use crate::geom::{Logical, Rect};
use crate::workspace::Workspace;

/// What a strip is measured against: the monitor that hosts its workspace.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Screen<'a> {
    pub config: &'a Config,
    pub monitor: Rect,
    pub work: Rect,
}

/// Room for rounding errors in `proportion * pixels`.
const ROUNDING: f64 = 1e-6;

impl Screen<'_> {
    /// Proportions are chosen so that columns adding up to 1 exactly fill the
    /// work area, gaps included.
    pub fn column_width(&self, column: &Column, alone: bool) -> Logical {
        if column.fullscreen {
            return self.monitor.size.w;
        }
        let gaps = self.config.gaps;
        let span = f64::from((self.work.size.w - gaps).max(0));
        let share = span * column.proportion(alone, self.config);
        let width = (share + ROUNDING).floor() as Logical - gaps;
        width.clamp(1, (self.work.size.w - 2 * gaps).max(1))
    }

    /// Each column's strip x and width, left to right.
    pub fn spans<'a>(&'a self, ws: &'a Workspace) -> impl Iterator<Item = (Logical, Logical)> + 'a {
        let alone = ws.is_alone();
        let gaps = self.config.gaps;
        ws.columns.iter().scan(gaps, move |x, column| {
            let width = self.column_width(column, alone);
            let left = *x;
            *x = left.saturating_add(width).saturating_add(gaps);
            Some((left, width))
        })
    }

    pub fn strip_width(&self, ws: &Workspace) -> Logical {
        self.spans(ws)
            .last()
            .map_or(0, |(x, w)| x + w + self.config.gaps)
    }

    /// The view offset that puts a fullscreen column at strip `x` exactly over
    /// the monitor.
    pub fn fullscreen_view(&self, x: Logical) -> Logical {
        x - (self.monitor.loc.x - self.work.loc.x)
    }

    /// Where the view should rest: the least movement from `ws.view` that shows
    /// the focused column, and never blank space while columns hide.
    pub fn target_view(&self, ws: &Workspace) -> Logical {
        let Some((x, width)) = self.spans(ws).nth(ws.focus) else {
            return 0;
        };
        if ws.focused_column().is_some_and(|c| c.fullscreen) {
            return self.fullscreen_view(x);
        }
        let gaps = self.config.gaps;
        let (left, right) = (x - gaps, x + width + gaps);
        let view = ws.view.max(right - self.work.size.w).min(left);
        view.clamp(0, (self.strip_width(ws) - self.work.size.w).max(0))
    }
}
