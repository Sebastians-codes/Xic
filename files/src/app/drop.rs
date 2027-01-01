//! Files dropped on the window from other programs and from other files windows.

use std::path::{Path, PathBuf};

use qxtui::Point;
use qxtui::core::{Drag, DropEffect, Ui};

use super::Files;
use super::carry::{Carried, How};

impl Files {
    /// What a drop of `drag` on the folder `into` would do. Another program's files are
    /// copied, never moved: it may delete what it hears was moved while the job is still
    /// reading it. Another files window's are moved by this one alone.
    pub fn drop_effect(&self, drag: &Drag, into: &Path) -> DropEffect {
        if let Some(carried) = drag.payload().downcast_ref::<Carried>() {
            return self.carried_effect(carried, drag, into);
        }
        // among search results a paste is meant for the words, and while the path is written in
        // it is meant for that
        let files = drag.offer().filter(|offer| {
            offer.has_files()
                && offer.allows(DropEffect::Copy)
                && !(offer.is_pasted() && self.writing.is_some())
        });
        let Some(offer) = files.filter(|_| self.tab().find.is_none()) else {
            return DropEffect::None;
        };
        match self.offered_how(offer, drag, into) {
            How::Copy => DropEffect::Copy,
            How::Move | How::Ask => DropEffect::Move,
        }
    }

    /// The same, and has the drag say so where `into` can't have what is dragged.
    pub fn drop_answer(&self, drag: &mut Drag, into: &Path) -> DropEffect {
        let effect = self.drop_effect(drag, into);
        let carried = drag.payload().downcast_ref::<Carried>();
        let refuses = |carried: &Carried| into == self.recent_file() || carried.holds(into);
        drag.refused |= effect == DropEffect::None && carried.is_some_and(refuses);
        effect
    }

    pub fn take_drop(&mut self, ui: &mut Ui<Self>, drag: &Drag, into: PathBuf) {
        if let Some(carried) = drag.payload().downcast_ref::<Carried>() {
            return self.put_carried(ui, carried, drag, into);
        }
        self.gone(ui);
        let Some(offer) = drag.offer() else { return };
        let how = self.offered_how(offer, drag, &into);
        self.real.get_mut().clear();
        self.take_files(ui, offer.paths(), into, how, drag.at(), offer.is_pasted());
    }

    /// Another window's files, dropped on `into` at `at`.
    pub fn take_files(
        &mut self,
        ui: &mut Ui<Self>,
        mut sources: Vec<PathBuf>,
        into: PathBuf,
        how: How,
        at: Point,
        pasted: bool,
    ) {
        // the list of recent files is a place with no folder behind it
        if into == self.recent_file() {
            ui.toast(if pasted { "Paste into a folder" } else { "Drop into a folder" });
            return;
        }
        if super::inside::within(&into) {
            ui.toast(super::inside::ONLY_LOOKED_INTO);
            return;
        }
        // dropped where it already is
        sources.retain(|source| source.parent() != Some(&into));
        let all = sources.len();
        sources.retain(|source| !into.starts_with(source));
        if sources.len() < all {
            ui.toast("A folder can't be dropped into itself");
        }
        if how == How::Ask && !sources.is_empty() {
            return self.drop_carried(ui, sources, into, how, at);
        }
        // a path pasted with the trash open may not have been meant for it
        self.put(ui, sources, into, how == How::Move, pasted || self.settings.ask_trash);
    }
}
