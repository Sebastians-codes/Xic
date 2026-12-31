//! Another folder, order or view comes in one frame: until its rows are there, with the pictures
//! that only have to be fetched, the window goes on showing what it did. Keys act on the new one
//! from the start. The same goes for a key that takes the cursor out of view among pictures, and
//! for a second half that opens or closes.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use qxtui::anim::AnimId;
use qxtui::core::{Id, Ui};

use super::halves::Sides;
use super::model::Listing;
use super::places::ShelfKind;
use super::views::{self, Mode, Spacing, Wanted};
use super::{Files, Msg};
use crate::read::State;
use crate::settings::{FolderView, View as ViewKind};
use crate::usage::UsageView;

/// How long what was left may stay. After this the new one shows as far as it has come.
const LONGEST: Duration = Duration::from_millis(200);

/// The same where only the cursor went elsewhere: a key that is held must not stutter.
const MOVED: Duration = Duration::from_millis(100);

/// What the window goes on showing.
pub struct Before {
    /// Which sides that is. One that shows and has nothing in `left` is as it is now.
    sides: Sides,
    left: [Option<Left>; 2],
    /// Runs since the last thing done; not yet where that is new.
    limit: Option<AnimId>,
    new: bool,
    /// It is the same folder in the same view, only further up or down.
    moved: bool,
}

/// What a side shows that is to show something else.
struct Left {
    path: PathBuf,
    listing: Listing,
    view: FolderView,
    spacing: Spacing,
    shelf: Option<ShelfKind>,
    depth: Option<usize>,
    walk: Vec<views::Pillar>,
    note: Option<String>,
    back: bool,
    forward: bool,
    /// Its disk use, where that showed, and whether the view goes with this.
    usage: Option<Id<UsageView>>,
    dropped: bool,
}

/// What is painted of a half.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub path: &'a Path,
    pub listing: &'a Listing,
    pub view: FolderView,
    pub spacing: Spacing,
    /// The shelf it is, where it shows no folder.
    pub shelf: Option<ShelfKind>,
    /// How many folders it lies in, and those shown beside it in columns.
    pub depth: Option<usize>,
    pub walk: views::Walk<'a>,
    /// Its disk use, which is then painted in place of the listing.
    pub usage: Option<Id<UsageView>>,
    /// Whether there is a folder to go back to, and one to go forward to.
    pub back: bool,
    pub forward: bool,
    /// It stands beside the half in use.
    pub calm: bool,
}

impl Files {
    /// The sides that show.
    pub fn sides(&self) -> Sides {
        self.before.as_ref().map_or_else(|| self.tabs[self.current].sides(), |before| before.sides)
    }

    fn left(&self, right: bool) -> Option<&Left> {
        self.before.as_ref()?.left[usize::from(right)].as_ref()
    }

    /// What shows of the half that `tab` speaks of.
    pub fn seen(&self) -> Seen<'_> {
        self.seen_at(self.looked_at())
    }

    /// What shows of the half in use.
    pub fn seen_in_use(&self) -> Seen<'_> {
        self.seen_at(self.sides().right)
    }

    pub fn seen_at(&self, right: bool) -> Seen<'_> {
        let sides = self.sides();
        let calm = sides.two && sides.right != right;
        if let Some(left) = self.left(right) {
            return Seen {
                path: &left.path,
                listing: &left.listing,
                view: left.view,
                spacing: left.spacing,
                shelf: left.shelf,
                depth: left.depth,
                walk: views::Walk::Kept(&left.walk),
                usage: left.usage,
                back: left.back,
                forward: left.forward,
                calm,
            };
        }
        let tab = self.half(right);
        Seen {
            path: tab.folder.path(),
            listing: &tab.listing,
            view: tab.view,
            spacing: self.spacing_of(tab),
            shelf: tab.shelf.as_ref().map(|shelf| shelf.kind),
            depth: tab.depth(),
            walk: views::Walk::Live(&tab.walk),
            usage: tab.usage.as_ref().map(|usage| usage.view()),
            back: !tab.back.is_empty(),
            forward: !tab.forward.is_empty(),
            calm,
        }
    }

    /// What is said where there are no rows.
    pub fn note(&self) -> Option<String> {
        match self.left(self.looked_at()) {
            Some(left) => left.note.clone(),
            None => views::note(self.tab()),
        }
    }

    /// Whether something else still shows than the half that `tab` speaks of.
    pub fn stays(&self) -> bool {
        self.before.as_ref().is_some_and(|before| {
            before.left[usize::from(self.looked_at())].is_some()
                || before.sides != self.tabs[self.current].sides()
        })
    }

    /// Called before something else is to show in the half in use: what shows now stays until
    /// that is ready.
    pub fn leave(&mut self) {
        let right = self.tabs[self.current].right;
        self.keep([!right, right]);
    }

    /// The same for all that shows, also before halves come or go.
    pub fn leave_all(&mut self) {
        self.keep([true, true]);
    }

    fn keep(&mut self, which: [bool; 2]) {
        let sides = self.sides();
        let left = [false, true].map(|right| {
            let more = which[usize::from(right)] && sides.show(right) && self.left(right).is_none();
            let seen = self.seen_at(right);
            // nothing has shown yet
            if !more || (seen.listing.shown.is_none() && seen.usage.is_none()) {
                return None;
            }
            Some(Left {
                path: seen.path.to_owned(),
                listing: seen.listing.clone(),
                view: seen.view,
                spacing: seen.spacing,
                shelf: seen.shelf,
                depth: seen.depth,
                walk: seen.walk.iter().cloned().collect(),
                note: views::note(self.half(right)),
                back: seen.back,
                forward: seen.forward,
                usage: seen.usage,
                dropped: false,
            })
        });
        if let Some(before) = &mut self.before {
            (before.new, before.moved) = (true, false);
            for (kept, left) in before.left.iter_mut().zip(left) {
                *kept = kept.take().or(left);
            }
        } else if left.iter().any(Option::is_some) {
            self.before = Some(Before { sides, left, limit: None, new: true, moved: false });
        }
    }

    /// The listing, for a key that moves the cursor. Further keys don't make the wait longer.
    pub fn moving(&mut self) -> &mut Listing {
        let view = self.tab().view.view;
        let waits = !matches!(view, ViewKind::Details | ViewKind::Compact | ViewKind::Tree);
        if waits && self.before.is_none() {
            self.leave();
            if let Some(before) = &mut self.before {
                before.moved = true;
            }
        }
        self.listing_mut()
    }

    /// Whether a view of disk use that its tab has no more use for still shows, and goes later.
    pub fn keeps(&mut self, view: Id<UsageView>) -> bool {
        let left = self.before.iter_mut().flat_map(|before| before.left.iter_mut().flatten());
        let mut left = left.filter(|left| left.usage == Some(view));
        left.next().map(|left| left.dropped = true).is_some()
    }

    /// The other half was taken into use.
    pub fn turned(&mut self) {
        let right = self.tabs[self.current].right;
        if let Some(before) = self.before.as_mut().filter(|before| before.sides.two) {
            before.sides.right = right;
        }
    }

    /// Goes over to what is to show if that is ready, else sees to what it needs.
    pub fn settle(&mut self, ui: &mut Ui<Self>) {
        let Some(before) = &mut self.before else { return };
        if std::mem::take(&mut before.new) {
            let longest = if before.moved { MOVED } else { LONGEST };
            let limit = ui.after(longest, || Msg::Late);
            if let Some(old) = before.limit.replace(limit) {
                ui.cancel(old);
            }
        }
        // a half that shows as it is holds nothing up
        let left = before.left.each_ref().map(Option::is_some);
        let (was, next) = (before.sides, self.tabs[self.current].sides());
        let new = |right| next.show(right) && (left[usize::from(right)] || !was.show(right));
        let rows = self.arrange(ui);
        let ready = [false, true].into_iter().zip(rows).all(|(right, rows)| {
            self.look_at_side(right);
            let tab = self.tab();
            // disk use and the results of a search come as they are found, and without room for
            // the rows there is nothing to wait for
            !new(right)
                || tab.usage.is_some()
                || tab.find.is_some()
                || rows.is_none_or(|rows| self.is_ready(rows))
        });
        self.aside.set(false);
        if ready {
            self.go_over(ui);
        }
    }

    pub fn go_over(&mut self, ui: &mut Ui<Self>) {
        let Some(before) = self.before.take() else { return };
        self.peeks.left();
        if let Some(limit) = before.limit {
            ui.cancel(limit);
        }
        for (right, left) in [false, true].into_iter().zip(before.left) {
            let Some(left) = left else { continue };
            let Some(view) = left.usage else { continue };
            if left.dropped {
                ui.remove(view);
            }
            // it had more room than the rows get beside the preview
            self.look_at_side(right);
            self.listing_mut().reveal = true;
            self.aside.set(false);
        }
        self.titles(ui);
    }

    /// Scrolls the current tab's halves to where they are to be, and asks for what is missing of
    /// the rows then in view. `None` for a side with no room or no rows.
    pub fn arrange(&mut self, ui: &mut Ui<Self>) -> [Option<Range<usize>>; 2] {
        let mut wanted = Wanted::default();
        let mut rows = [None, None];
        // the half in use has its pictures first
        let used = self.tabs[self.current].right;
        for right in [used, !used] {
            rows[usize::from(right)] = self.lay(ui, right, &mut wanted);
        }
        self.ask_pictures(ui, wanted);
        // a folder that both show is painted as large as the larger needs it
        let larger = self.half(true).mode().tile() > self.half(false).mode().tile();
        let mut drawn = HashSet::new();
        for right in [larger, !larger] {
            self.look_at_side(right);
            let tiles = self.tab().mode().tiles();
            if let (Some(rows), Some(size)) = (&rows[usize::from(right)], tiles) {
                views::draw_folders(self, ui, size, rows.clone(), &mut drawn);
            }
        }
        for right in [used, !used] {
            self.look_at_side(right);
            if rows[usize::from(right)].is_some()
                && let Mode::Gallery(strip) = self.tab().mode()
                && let Some(high) = strip.large()
                && let Some(at) = self.listing().cursor_row()
            {
                let room = qxtui::Size::new(self.tab().width, high);
                super::gallery::draw_sign(self, ui, room, at);
            }
        }
        self.aside.set(false);
        self.show_large(ui);
        rows
    }

    /// The same for one side, which adds to what is `wanted`.
    fn lay(&mut self, ui: &mut Ui<Self>, right: bool, wanted: &mut Wanted) -> Option<Range<usize>> {
        if !self.tabs[self.current].sides().show(right) || self.half(right).usage.is_some() {
            return None;
        }
        // the pane has no room of its own while disk use has it
        let kept = [false, true].map(|right| self.left(right).and_then(|left| left.usage));
        let room = self.room(ui, right, kept);
        self.look_at_side(right);
        (self.tab_mut().width, self.tab_mut().height) = (room.w, room.h);
        self.tab_mut().fit_tree();
        let (mode, spacing) = (self.tab().mode(), self.spacing_of(self.tab()));
        let flow = views::flow(self.listing(), mode, spacing, room.w);
        // not laid out yet: scrolling to the cursor now would go by a room that isn't there
        if room.w < 1 || room.h <= flow.shape.head {
            return None;
        }
        self.tab_mut().across = flow.shape.across as isize;
        // a line dragged or a smaller window takes no row from sight that was in it
        let squeezed =
            self.tab().laid.is_some_and(|(w, h, seen)| seen && (w, h) != (room.w, room.h));
        let listing = self.listing_mut();
        let mut offset = listing.offset;
        if std::mem::take(&mut listing.reveal) || squeezed {
            offset = flow.reveal(offset, listing.cursor, room.h);
        }
        listing.scroll_to(&flow, room.h, offset);
        let seen = flow.sees(listing.offset, listing.cursor, room.h);
        self.tab_mut().laid = Some((room.w, room.h, seen));
        let listing = self.listing();
        let shown = flow.shown(listing.offset, room.h);
        self.walk(ui, mode);
        // the rows of a search are not the folder's
        if self.tab().find.is_none() {
            self.tab_mut().in_view(shown.clone());
        }
        if let Some(size) = mode.tiles() {
            views::want(self, size, ui.cell_pixels(), shown.clone(), wanted);
        }
        Some(shown)
    }

    /// Whether nothing of the half that `tab` speaks of would still change that comes by itself
    /// in a moment. A picture that has yet to be made doesn't count.
    fn is_ready(&self, rows: Range<usize>) -> bool {
        let listing = self.listing();
        let walked = self.tab().walk.iter().all(|held| held.pillar.is_read());
        if self.before.as_ref().is_some_and(|before| before.moved) {
            if self.tab().view.view == ViewKind::Columns {
                return walked;
            }
            let left = self.left(self.looked_at());
            return left.is_none_or(|left| left.listing.offset == listing.offset)
                || views::has_pictures(self, rows);
        }
        let Some(shown) = listing.shown.as_ref().filter(|shown| shown.look == listing.look) else {
            return false;
        };
        let known = |at: usize| shown.get(at).is_none_or(|entry| entry.facts.is_some());
        let whole = match shown.state {
            State::Reading => shown.settled && rows.clone().all(known),
            _ => true,
        };
        let pictured = self.tab().mode().tiles().is_none();
        whole && walked && (pictured || views::has_pictures(self, rows))
    }
}
