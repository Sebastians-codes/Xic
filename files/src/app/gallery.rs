//! The gallery's large preview: what each half's shows, and what the mouse does on it.

use std::any::Any;
use std::collections::HashSet;
use std::time::{Duration, UNIX_EPOCH};

use qxtui::core::canvas::Canvas;
use qxtui::core::{Graphics, Ui};
use qxtui::terminal::MouseEvent;
use qxtui::{Point, Rect, Size};

use super::Files;
use super::model::Take;
use super::views::{self, Mode};
use crate::preview::{Facts, Kind, Preview};
use crate::settings::View as ViewKind;

impl Files {
    /// The preview that shows the file under the cursor of the half in use.
    pub(super) fn previewer(&self) -> qxtui::core::Id<Preview> {
        match self.in_gallery() {
            true => self.panes.large[usize::from(self.sides().right)],
            false => self.panes.side,
        }
    }

    /// Has each half's gallery show the file under its cursor, and puts away the preview of a
    /// half that is none.
    pub(super) fn show_large(&mut self, ui: &mut Ui<Self>) {
        for right in [false, true] {
            let at = usize::from(right);
            let there = self.tabs[self.current].sides().show(right) && {
                let half = self.half(right);
                half.view.view == ViewKind::Gallery && half.usage.is_none()
            };
            self.look_at_side(right);
            // over a folder that was left stands what stood there
            if there && self.open.is_none() && self.stays() {
                self.aside.set(false);
                continue;
            }
            let rows = match there.then(|| self.tab().mode()) {
                Some(Mode::Gallery(strip)) => strip.large(),
                _ => None,
            };
            let shows = rows.is_some() && self.open.is_none();
            // a member of an archive is told of by its row, never read
            let member = shows.then(|| self.member_facts()).flatten();
            let now = shows.then(|| self.here()).flatten().map(|(path, _)| (path, self.stamp()));
            let was = std::mem::replace(&mut self.larger[at], now.clone());
            let moved = was.as_ref().map(|was| &was.0) != now.as_ref().map(|now| &now.0);
            let changed = !moved && was != now;
            let near = (moved && member.is_none()).then(|| self.beside_cursor());
            self.aside.set(false);

            let used = right == self.tabs[self.current].right;
            let large = self.panes.large[at];
            if let Some(rows) = rows
                && ui.style(large).is_some_and(|style| style.height != Some(rows))
                && let Some(style) = ui.style_mut(large)
            {
                style.height = Some(rows);
            }
            // a child of the pane only while it shows: a widget with children has no hints,
            // which the other views give
            let pane = self.panes.folder[at];
            let attached = ui.parent(large) == Some(pane.into());
            if now.is_some() && !attached {
                ui.attach(pane, large);
            }
            let leaves = now.is_none() && attached;
            // every frame comes by here, and a widget that is handled is painted anew
            let Some(preview) = ui.get(large) else { continue };
            let stale = preview.path() != now.as_ref().map(|now| now.0.as_path());
            if !stale && !changed && preview.plays == used {
                if leaves {
                    self.put_away(ui, at);
                }
                continue;
            }
            ui.with(self, large, |preview, cx| {
                // two that play at once are one too many
                preview.plays = used;
                match now {
                    None => preview.clear(cx),
                    Some(_) if let Some((facts, words)) = member => {
                        preview.listed(cx, facts, words);
                    }
                    Some((path, _)) => {
                        preview.show(cx, &path);
                        if changed {
                            preview.look_again(cx);
                        }
                        if let Some(near) = near {
                            preview.ahead(cx, &near);
                        }
                    }
                }
            });
            if leaves {
                self.put_away(ui, at);
            }
        }
    }

    /// What the row under the cursor says of a member of an archive, and what stands for its
    /// content. None outside an archive.
    fn member_facts(&self) -> Option<(Facts, &'static str)> {
        let listing = self.listing();
        let entry = listing.entry(listing.cursor_row().filter(|_| self.in_archive())?)?;
        let about = entry.facts;
        let modified = about.and_then(|about| u64::try_from(about.modified).ok());
        let facts = Facts {
            path: listing.shown.as_ref()?.path_of(&entry),
            mime: if entry.is_folder() { "inode/directory".to_owned() } else { String::new() },
            kind: Kind::Binary,
            size: about.map_or(0, |about| about.size),
            modified: modified
                .filter(|&since| since > 0)
                .map(|since| UNIX_EPOCH + Duration::from_nanos(since)),
            content: Vec::new(),
        };
        let words = if entry.is_folder() { "A folder" } else { "No preview inside an archive" };
        Some((facts, words))
    }

    fn put_away(&mut self, ui: &mut Ui<Self>, at: usize) {
        let large = self.panes.large[at];
        if ui.focused() == Some(large.into()) {
            ui.focus(self.pane());
        }
        ui.detach(large);
    }

    /// A press on a gallery's large preview that is about the file and not what it shows.
    pub(super) fn pressed_large(&mut self, ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        let under = ui.widget_at(self, event.x, event.y);
        if !self.panes.large.iter().any(|&large| under == Some(large.into())) {
            return false;
        }
        match event.button {
            2 => {
                let listing = self.listing_mut();
                if let Some(at) = listing.cursor_row()
                    && !listing.is_selected(at)
                {
                    listing.take(at, Take::One);
                }
                self.row_menu(ui, Point::new(event.x, event.y));
            }
            _ => return false,
        }
        self.changed(ui);
        true
    }
}

/// Stands over the words of a file the preview has nothing to show of: a folder's picture, or
/// the page that says what a file is.
pub fn sign(
    app: &dyn Any,
    facts: &Facts,
    graphics: Graphics,
    canvas: &mut Canvas<'_>,
    room: Rect,
) -> Option<Rect> {
    let app = app.downcast_ref::<Files>()?;
    // of the two galleries, the one whose cursor is on it
    let drawn =
        [false, true].into_iter().filter(|&right| app.sides().show(right)).find_map(|right| {
            app.look_at_side(right);
            let listing = app.listing();
            let entry = listing.entry(listing.cursor_row()?)?;
            let path = listing.shown.as_ref()?.path_of(&entry);
            (path == facts.path)
                .then(|| views::large_sign((app, graphics), canvas, (&entry, &path), room))
                .flatten()
        });
    app.aside.set(false);
    drawn
}

/// Has the large sign of the folder at `at` painted, for a preview of so many cells.
pub(super) fn draw_sign(app: &mut Files, ui: &mut Ui<Files>, room: Size, at: usize) {
    // what the preview's caption and the words leave of it
    let above = if room.h >= 12 { 3 } else { 1 };
    let Some(size) = views::sign_size(Size::new(room.w, room.h - above - 2)) else { return };
    let listing = app.listing();
    let Some((path, _)) = listing.entry(at).and_then(|entry| {
        entry
            .is_folder()
            .then(|| listing.shown.as_ref().map(|shown| (shown.path_of(&entry), ())))?
    }) else {
        return;
    };
    // a folder's own pictures come in one size, and that is the strip's
    let mut drawn = HashSet::from([path]);
    views::draw_folders(app, ui, size, at..at + 1, &mut drawn);
}
