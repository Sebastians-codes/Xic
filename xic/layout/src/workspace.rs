//! One declared workspace: a strip of columns (and, from M9, floating windows),
//! its focused column and its view. It doesn't know which monitor shows it.

use crate::column::Column;
use crate::geom::Logical;
use crate::model::WindowId;
use crate::monitor::MonitorId;

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub(crate) name: String,
    /// Where it belongs, whether or not that monitor is connected.
    pub(crate) home: Option<MonitorId>,
    pub(crate) columns: Vec<Column>,
    /// Index into `columns`; 0 when there are none.
    pub(crate) focus: usize,
    /// Empty until M9.
    pub(crate) floating: Vec<WindowId>,
    /// Target view offset: the strip coordinate at the work area's left edge.
    pub(crate) view: Logical,
}

impl Workspace {
    pub(crate) fn new(name: String, home: Option<MonitorId>) -> Self {
        Workspace {
            name,
            home,
            columns: Vec::new(),
            focus: 0,
            floating: Vec::new(),
            view: 0,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn focused_column(&self) -> Option<&Column> {
        self.columns.get(self.focus)
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.focused_column()?.focused()
    }

    pub fn view(&self) -> Logical {
        self.view
    }

    /// Exactly one tiled window: it is shown full width unless the user chose
    /// a width.
    pub(crate) fn is_alone(&self) -> bool {
        matches!(self.columns.as_slice(), [only] if only.windows.len() == 1)
    }

    /// Puts the column right of the focused one and focuses it.
    pub(crate) fn insert_after_focus(&mut self, column: Column) {
        let at = (self.focus + 1).min(self.columns.len());
        self.insert(at, column);
    }

    /// Puts the column at `at` and focuses it.
    pub(crate) fn insert(&mut self, at: usize, column: Column) {
        let at = at.min(self.columns.len());
        self.columns.insert(at, column);
        self.focus = at;
    }

    /// Takes a column out. When it was focused, focus goes to its left
    /// neighbour, or the right one if it was first.
    pub(crate) fn take(&mut self, index: usize) -> Column {
        let column = self.columns.remove(index);
        if index <= self.focus {
            self.focus = self.focus.saturating_sub(1);
        }
        column
    }

    pub(crate) fn take_focused(&mut self) -> Option<Column> {
        (self.focus < self.columns.len()).then(|| self.take(self.focus))
    }

    /// Removes a window wherever it is; false when it isn't here.
    pub(crate) fn remove_window(&mut self, window: WindowId) -> bool {
        if let Some(i) = self.floating.iter().position(|&w| w == window) {
            self.floating.remove(i);
            return true;
        }
        for (c, column) in self.columns.iter_mut().enumerate() {
            if let Some(i) = column.windows.iter().position(|&w| w == window) {
                if column.remove(i) {
                    self.take(c);
                }
                return true;
            }
        }
        false
    }
}
