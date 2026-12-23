//! A column: windows stacked top to bottom, one of them focused, and how wide
//! the column wants to be.

use crate::config::Config;
use crate::model::WindowId;

pub const FULL: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Width {
    /// The default width, or full while its window is alone on the workspace.
    #[default]
    Auto,
    /// Set by the user; auto-full leaves it alone.
    User(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// Never empty.
    pub(crate) windows: Vec<WindowId>,
    pub(crate) focus: usize,
    pub(crate) width: Width,
    pub(crate) pinned: bool,
    /// Covers the whole monitor. A fullscreen column holds one window.
    pub(crate) fullscreen: bool,
    /// How the rows share the height, by window: empty, evenly. A window
    /// with no share of its own has the others' average.
    pub(crate) heights: Vec<(WindowId, f64)>,
}

impl Column {
    pub(crate) fn new(window: WindowId) -> Self {
        Column {
            windows: vec![window],
            focus: 0,
            width: Width::Auto,
            pinned: false,
            fullscreen: false,
            heights: Vec::new(),
        }
    }

    pub fn windows(&self) -> &[WindowId] {
        &self.windows
    }

    pub fn focused(&self) -> Option<WindowId> {
        self.windows.get(self.focus).copied()
    }

    pub fn width(&self) -> Width {
        self.width
    }

    /// Each window's share of the height, relative to the others', asked by
    /// the row it is in: the one set for it, else the average of those set.
    pub(crate) fn shares(&self) -> impl Fn(usize, WindowId) -> f64 {
        // Heights are set for all rows at once, so a window is mostly found
        // at its row.
        let of = |row: usize, window: WindowId| {
            let here = self.heights.get(row).filter(|h| h.0 == window);
            let found = here.or_else(|| self.heights.iter().find(|h| h.0 == window));
            found.map(|h| h.1)
        };
        let (mut sum, mut count) = (0.0, 0);
        if !self.heights.is_empty() {
            let rows = self.windows.iter().enumerate();
            for height in rows.filter_map(|(row, &w)| of(row, w)) {
                (sum, count) = (sum + height, count + 1);
            }
        }
        let other = match count {
            0 => 1.0,
            _ => sum / f64::from(count),
        };
        move |row, window| of(row, window).unwrap_or(other)
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// The share of the work area it takes; `alone` when its window is the only
    /// tiled one on the workspace.
    pub(crate) fn proportion(&self, alone: bool, config: &Config) -> f64 {
        match self.width {
            _ if self.pinned => FULL,
            Width::User(p) => p,
            Width::Auto if alone => FULL,
            Width::Auto => config.default_width,
        }
    }

    /// Takes the window out; true when the column is left empty.
    pub(crate) fn remove(&mut self, index: usize) -> bool {
        self.windows.remove(index);
        if index < self.focus {
            self.focus -= 1;
        }
        self.focus = self.focus.min(self.windows.len().saturating_sub(1));
        self.windows.is_empty()
    }
}
