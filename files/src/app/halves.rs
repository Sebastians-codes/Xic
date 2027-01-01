//! Two folders side by side in a tab. The tab in the strip is the half in use, and the other
//! waits inside it, so that whatever acts on "the tab" cannot act on the half not in use.
//! Going over to the other half swaps the two.

use std::path::PathBuf;

use qxtui::Rect;
use qxtui::core::{Id, Ui, WidgetId};
use qxtui::widgets::Split;

use super::commands::Do;
use super::pathbar::PathBar;
use super::places::ShelfKind;
use super::views::{Mode, Pane};
use super::{Files, LEAST_BESIDE, Msg, Spot, Tab};
use crate::ops::Op;
use crate::usage::UsageView;

/// The sides of the window that show: both or one, and the one in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub two: bool,
    pub right: bool,
}

impl Sides {
    pub fn show(self, right: bool) -> bool {
        self.two || self.right == right
    }
}

impl Tab {
    pub(super) fn sides(&self) -> Sides {
        Sides { two: self.other.is_some(), right: self.right }
    }

    /// How the folder is drawn in the room this half has.
    pub(super) fn mode(&self) -> Mode {
        self.mode_in(self.width)
    }
}

impl Files {
    /// The tab's half in use; while the other is being drawn or scrolled, that one.
    pub(super) fn tab(&self) -> &Tab {
        let tab = &self.tabs[self.current];
        match &tab.other {
            Some(other) if self.aside.get() => other,
            _ => tab,
        }
    }

    pub(super) fn tab_mut(&mut self) -> &mut Tab {
        let aside = self.aside.get();
        let tab = &mut self.tabs[self.current];
        match tab.other {
            Some(_) if aside => tab.other.as_deref_mut().expect("just seen"),
            _ => tab,
        }
    }

    /// Has `tab` and `listing` speak of the half on this side until it is set back.
    pub(super) fn look_at_side(&self, right: bool) {
        self.aside.set(self.tabs[self.current].right != right);
    }

    /// The side that `tab` speaks of.
    pub(super) fn looked_at(&self) -> bool {
        self.tabs[self.current].right != self.aside.get()
    }

    /// The current tab's half on this side, or the only one it has.
    pub(super) fn half(&self, right: bool) -> &Tab {
        let tab = &self.tabs[self.current];
        tab.other.as_deref().filter(|_| tab.right != right).unwrap_or(tab)
    }

    /// Every half of every tab.
    pub(super) fn halves(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().flat_map(|tab| std::iter::once(tab).chain(tab.other.as_deref()))
    }

    /// Makes the other half of the tab at `at` the one in `tabs`, if it has one.
    pub(super) fn swap_halves(&mut self, at: usize) -> bool {
        let tab = &mut self.tabs[at];
        let Some(mut other) = tab.other.take() else { return false };
        std::mem::swap(tab, &mut *other);
        tab.other = Some(other);
        if at == self.current {
            self.turned();
        }
        true
    }

    /// Does `f` with every half in turn standing at its tab's place in `tabs`.
    pub(super) fn each_half(&mut self, mut f: impl FnMut(&mut Self, usize)) {
        for at in 0..self.tabs.len() {
            f(self, at);
            if self.swap_halves(at) {
                f(self, at);
                self.swap_halves(at);
            }
        }
    }

    /// The pane of the half in use.
    pub(super) fn pane(&self) -> Id<Pane> {
        self.panes.folder[usize::from(self.sides().right)]
    }

    /// Goes over to the other half.
    pub(super) fn turn_half(&mut self, ui: &mut Ui<Self>) {
        if !self.swap_halves(self.current) {
            return;
        }
        self.pending = None;
        self.titles(ui);
        self.fit_halves(ui);
        self.sync_usage(ui);
        self.focus_folder(ui);
    }

    /// The keys go to what the half in use shows.
    pub(super) fn focus_folder(&mut self, ui: &mut Ui<Self>) {
        match self.viewing {
            Some(view) => ui.focus(view),
            None => ui.focus(self.pane()),
        }
    }

    /// A press in the half not in use takes it into use, and then does what it always does.
    pub(super) fn pressed_at(&mut self, ui: &mut Ui<Self>, x: i32, y: i32) {
        let sides = self.sides();
        if !sides.two {
            return;
        }
        let other = self.panes.column[usize::from(!sides.right)].raw();
        let mut at: Option<WidgetId> = ui.widget_at(self, x, y);
        while let Some(id) = at {
            if id == other {
                self.turn_half(ui);
                self.changed(ui);
                return;
            }
            at = ui.parent(id);
        }
    }

    /// Whether the window is wide enough for both halves of a tab that has two.
    fn both_fit(&self, width: i32) -> bool {
        width <= 0 || width > 2 * LEAST_BESIDE.0
    }

    /// The room for the rows of a side as the current tab is to show. Until it does, that is
    /// the pane's own, or that of a view of disk use `kept` in its place, or what the pane will
    /// have where a half comes or goes.
    pub(super) fn room(
        &self,
        ui: &Ui<Self>,
        right: bool,
        kept: [Option<Id<UsageView>>; 2],
    ) -> Rect {
        let rect = |right| {
            let pane = self.panes.folder[usize::from(right)];
            kept[usize::from(right)].map_or_else(|| ui.rect(pane), |view| ui.rect(view))
        };
        let (now, next) = (self.sides(), self.tabs[self.current].sides());
        if now.two == next.two && now.show(right) {
            return rect(right);
        }
        let all = ui.rect(self.panes.halves).w;
        let w = if !next.two || !self.both_fit(all) {
            if next.right == right { all } else { 0 }
        } else {
            let held = ui.get(self.panes.halves).and_then(Split::held);
            let least = LEAST_BESIDE.0;
            let second = held.unwrap_or(all / 2).clamp(least, (all - 1 - least).max(least));
            if right { second } else { all - 1 - second }
        };
        Rect { w, ..rect(now.right) }
    }

    /// Whether both halves show, side by side.
    fn both_show(&self, ui: &Ui<Self>) -> bool {
        self.sides().two && self.both_fit(ui.rect(self.panes.halves).w)
    }

    /// The path bar over the folder in use.
    pub(super) fn path_bar(&self, ui: &Ui<Self>) -> Id<PathBar> {
        match self.both_show(ui) {
            true => self.panes.path[usize::from(self.sides().right)],
            false => self.panes.page_path,
        }
    }

    /// Shows the sides that are to show and there is room for.
    pub(super) fn fit_halves(&self, ui: &mut Ui<Self>) {
        let sides = self.sides();
        let both = self.both_show(ui);
        for right in [false, true] {
            let at = usize::from(right);
            ui.set_collapsed(self.panes.column[at], !both && sides.right != right);
            ui.set_collapsed(self.panes.path[at], !both);
        }
        ui.set_collapsed(self.panes.page_path, both);
    }

    /// Gives the current tab a second half on `path`, beside the one in use.
    pub(super) fn add_half(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        let mut other = self.tab_on(ui, path);
        other.right = !self.tabs[self.current].right;
        self.tabs[self.current].other = Some(Box::new(other));
    }

    /// Opens or closes the second half; closing keeps the one in use.
    pub(super) fn show_two(&mut self, ui: &mut Ui<Self>, two: bool) {
        if two == self.tabs[self.current].other.is_some() {
            return;
        }
        self.leave_all();
        if two {
            let path = self.tab().folder.path().to_owned();
            self.add_half(ui, path);
        } else if self.swap_halves(self.current) {
            self.drop_usage(ui, self.current);
            self.swap_halves(self.current);
            self.tabs[self.current].other = None;
        }
        self.fit_halves(ui);
        self.sync_usage(ui);
        self.focus_folder(ui);
    }

    pub(super) fn toggle_two(&mut self, ui: &mut Ui<Self>) {
        let two = self.tabs[self.current].other.is_some();
        self.show_two(ui, !two);
    }

    /// Opens `path` in the other half, which the tab is given if it has none.
    pub(super) fn open_beside(&mut self, ui: &mut Ui<Self>, path: PathBuf) {
        if self.tabs[self.current].other.is_none() {
            self.leave_all();
            self.add_half(ui, path);
        } else {
            self.swap_halves(self.current);
            let usage = self.counts(&path);
            self.go_to(ui, Spot { path, usage });
            self.swap_halves(self.current);
            self.titles(ui);
        }
        self.fit_halves(ui);
        self.sync_usage(ui);
        self.focus_folder(ui);
    }

    /// Copies or moves what is chosen into the other half's folder.
    pub(super) fn send_across(&mut self, ui: &mut Ui<Self>, moving: bool) {
        let Some(other) = &self.tabs[self.current].other else {
            let key = self.key_hints(ui)(Do::TwoFolders);
            let with = key.map_or_else(String::new, |key| format!(" with {key}"));
            ui.toast(format!("Open a second folder{with} first"));
            return;
        };
        let into = other.folder.path().to_owned();
        if other.find.is_some() || other.usage.is_some() || other.shelf.is_some() {
            ui.toast("The other side shows no folder");
            return;
        }
        let sources = self.listing().targets_whole();
        if sources.is_empty() {
            return;
        }
        // what is moved out of the trash would leave its note behind
        if moving && self.shelf_kind() == Some(ShelfKind::Trash) {
            ui.toast("Put it back, or copy it out");
        } else if self.in_archive() {
            if moving {
                self.only_looked_into(ui);
            } else {
                self.unpack_chosen(ui, into);
            }
        } else if !moving {
            self.start(ui, Op::Copy { sources, into });
        } else if sources.iter().all(|path| path.parent() == Some(&into)) {
            ui.toast("Both sides show this folder");
        } else {
            self.listing_mut().clear();
            self.start(ui, Op::Move { sources, into });
        }
    }

    /// Remembers where the line between the halves was put.
    pub(super) fn keep_halves_size(&mut self, ui: &mut Ui<Self>) {
        let cells = ui.get(self.panes.halves).and_then(Split::held).unwrap_or(0);
        self.settings.split_width = u32::try_from(cells).unwrap_or(0);
        self.save();
    }
}

/// What the row menu of a folder and the menu of a half of two add.
pub(super) fn to_other_items() -> [(&'static str, Do, Msg); 2] {
    [
        ("Copy to the other side", Do::CopyAcross, Msg::ToOther(false)),
        ("Move to the other side", Do::MoveAcross, Msg::ToOther(true)),
    ]
}
