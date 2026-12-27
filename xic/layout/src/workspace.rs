//! One declared workspace: a strip of columns (and floating windows above
//! it), what has the focus and its view. It doesn't know which monitor shows it.

use crate::column::Column;
use crate::geom::Logical;
use crate::model::WindowId;
use crate::monitor::MonitorId;
use crate::view::View;

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub(crate) name: String,
    /// Where it belongs, whether or not that monitor is connected.
    pub(crate) home: Option<MonitorId>,
    /// The connector it was moved to, used only among monitors that share
    /// `home`'s identity.
    pub(crate) tie: Option<String>,
    pub(crate) columns: Vec<Column>,
    /// Index into `columns`; 0 when there are none.
    pub(crate) focus: usize,
    /// The floating windows, the topmost last.
    pub(crate) floating: Vec<WindowId>,
    /// The float that has the focus; `None` while the strip has it.
    pub(crate) float_focus: Option<WindowId>,
    pub(crate) view: View,
    /// What its row of the overview covers, while one shows it.
    pub(crate) held: Option<crate::held::Held>,
}

impl Workspace {
    pub(crate) fn new(name: String, home: Option<MonitorId>) -> Self {
        Workspace {
            name,
            home,
            tie: None,
            columns: Vec::new(),
            focus: 0,
            floating: Vec::new(),
            float_focus: None,
            view: View::default(),
            held: None,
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

    /// The floating windows, bottom to top.
    pub fn floating(&self) -> &[WindowId] {
        &self.floating
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        let tiled = || self.focused_column()?.focused();
        self.float_focus.or_else(tiled)
    }

    /// The view offset it rests at.
    pub fn view(&self) -> Logical {
        self.view.target
    }

    /// The view offset now; differs from [`view`](Self::view) while moving.
    pub fn offset(&self) -> Logical {
        self.view.offset
    }

    /// Exactly one tiled window: it is shown full width unless the user chose
    /// a width.
    pub(crate) fn is_alone(&self) -> bool {
        matches!(self.columns.as_slice(), [only] if only.windows.len() == 1)
    }

    /// Puts the column right of the focused one and focuses it; left of it
    /// where the blank is there.
    pub(crate) fn insert_after_focus(&mut self, column: Column) {
        let next = if self.view.right { 0 } else { 1 };
        let at = (self.focus + next).min(self.columns.len());
        self.insert(at, column);
    }

    /// Puts the column at `at` and focuses it.
    pub(crate) fn insert(&mut self, at: usize, column: Column) {
        let at = at.min(self.columns.len());
        self.columns.insert(at, column);
        self.focus = at;
        self.float_focus = None;
        self.view.follow();
    }

    /// Puts a column at `at` and leaves the focus on what had it.
    pub(crate) fn slip_in(&mut self, at: usize, column: Column) {
        if at <= self.focus {
            self.view.follow();
            if !self.columns.is_empty() {
                self.focus += 1;
            }
        }
        self.columns.insert(at, column);
    }

    /// Puts a window into a column at `row`, with its share of the height if
    /// it has one, and leaves the focus on what had it.
    pub(crate) fn join(&mut self, column: usize, row: usize, window: WindowId, share: Option<f64>) {
        let column = &mut self.columns[column];
        column.windows.insert(row, window);
        if row <= column.focus {
            column.focus += 1;
        }
        column.heights.extend(share.map(|s| (window, s)));
    }

    /// Takes a column out. When it was focused, focus goes to its left
    /// neighbour, or the right one if it was first.
    pub(crate) fn take(&mut self, index: usize) -> Column {
        if index == self.focus {
            self.view.follow();
        }
        let column = self.columns.remove(index);
        if index <= self.focus {
            self.focus = self.focus.saturating_sub(1);
        }
        column
    }

    pub(crate) fn take_focused(&mut self) -> Option<Column> {
        (self.focus < self.columns.len()).then(|| self.take(self.focus))
    }

    /// A fullscreen window needs a column to itself; one leaving a stack takes
    /// the stack's width and pin along, so leaving fullscreen restores them.
    /// Focus stays on whatever had it.
    pub(crate) fn set_fullscreen(&mut self, window: WindowId, on: bool) {
        let found =
            self.columns.iter().enumerate().find_map(|(c, column)| {
                Some((c, column.windows.iter().position(|&w| w == window)?))
            });
        let Some((c, row)) = found else {
            return;
        };
        if c == self.focus {
            self.view.follow();
        }
        let column = &mut self.columns[c];
        if !on || column.windows.len() == 1 {
            column.fullscreen = on;
            return;
        }
        let had_focus = c == self.focus && column.focus == row;
        column.remove(row);
        let own = Column {
            width: column.width,
            pinned: column.pinned,
            fullscreen: true,
            ..Column::new(window)
        };
        self.columns.insert(c + 1, own);
        if had_focus || self.focus > c {
            self.focus += 1;
        }
    }

    /// Removes a window wherever it is; false when it isn't here.
    pub(crate) fn remove_window(&mut self, window: WindowId) -> bool {
        if let Some(i) = self.floating.iter().position(|&w| w == window) {
            self.floating.remove(i);
            return true;
        }
        for (c, column) in self.columns.iter_mut().enumerate() {
            if let Some(i) = column.windows.iter().position(|&w| w == window) {
                if c == self.focus && i == column.focus {
                    self.view.follow();
                }
                if column.remove(i) {
                    self.take(c);
                }
                return true;
            }
        }
        false
    }
}
