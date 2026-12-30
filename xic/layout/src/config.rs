//! What the layout is told once: the declared workspaces and the sizes.

use std::time::Duration;

use crate::geom::Logical;
use crate::monitor::MonitorId;
use crate::view::ViewMode;

#[derive(Debug, Clone, PartialEq)]
pub struct WorkspaceDecl {
    pub name: String,
    /// The monitor it belongs to; `None` lives on the primary.
    pub monitor: Option<MonitorId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub workspaces: Vec<WorkspaceDecl>,
    /// Hosts the workspaces whose own monitor is missing, with no monitor
    /// that is none of these to stand in for it.
    pub primary: Option<MonitorId>,
    /// The connector that tells it from others alike.
    pub primary_on: Option<String>,
    pub gaps: Logical,
    /// Column widths are proportions of the work area, in (0, 1].
    pub default_width: f64,
    /// Ascending.
    pub presets: Vec<f64>,
    pub width_step: f64,
    pub min_width: f64,
    pub wheel_cooldown: Duration,
    pub view_mode: ViewMode,
    /// Of the critically damped spring that moves the view.
    pub spring_stiffness: f64,
    /// Windows slide to new places and workspaces past each other, with the
    /// same spring; off, they jump.
    pub animate_windows: bool,
    /// Workspaces belong to no monitor until something is on them: `free.rs`.
    pub free_workspaces: bool,
}

/// One of the settings that can be changed while the layout lives; the
/// caller has checked its value.
#[derive(Debug, Clone, PartialEq)]
pub enum Tune {
    Gaps(Logical),
    DefaultWidth(f64),
    /// Ascending.
    Presets(Vec<f64>),
    WidthStep(f64),
    MinWidth(f64),
    WheelCooldown(Duration),
    ViewMode(ViewMode),
    SpringStiffness(f64),
    AnimateWindows(bool),
    FreeWorkspaces(bool),
    /// The primary monitor, and its connector if there may be others alike.
    Primary(MonitorId, Option<String>),
}

impl Config {
    pub(crate) fn tune(&mut self, tune: Tune) {
        match tune {
            Tune::Gaps(gaps) => self.gaps = gaps,
            Tune::DefaultWidth(share) => self.default_width = share,
            Tune::Presets(presets) => self.presets = presets,
            Tune::WidthStep(step) => self.width_step = step,
            Tune::MinWidth(share) => self.min_width = share,
            Tune::WheelCooldown(cooldown) => self.wheel_cooldown = cooldown,
            Tune::ViewMode(mode) => self.view_mode = mode,
            Tune::SpringStiffness(stiffness) => self.spring_stiffness = stiffness,
            Tune::AnimateWindows(on) => self.animate_windows = on,
            Tune::FreeWorkspaces(on) => self.free_workspaces = on,
            Tune::Primary(id, on) => (self.primary, self.primary_on) = (Some(id), on),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            workspaces: Vec::new(),
            primary: None,
            primary_on: None,
            gaps: 4,
            default_width: 0.5,
            presets: vec![1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0],
            width_step: 0.1,
            min_width: 0.1,
            wheel_cooldown: Duration::from_millis(150),
            view_mode: ViewMode::SnapToEdge,
            spring_stiffness: 2500.0,
            animate_windows: false,
            free_workspaces: false,
        }
    }
}
