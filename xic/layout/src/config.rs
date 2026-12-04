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
    /// Hosts the workspaces whose own monitor is missing.
    pub primary: Option<MonitorId>,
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
}

impl Default for Config {
    fn default() -> Self {
        Config {
            workspaces: Vec::new(),
            primary: None,
            gaps: 4,
            default_width: 0.5,
            presets: vec![1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0],
            width_step: 0.1,
            min_width: 0.1,
            wheel_cooldown: Duration::from_millis(150),
            view_mode: ViewMode::SnapToEdge,
            spring_stiffness: 2500.0,
        }
    }
}
