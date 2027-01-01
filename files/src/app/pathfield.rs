//! The path as text, in place of its parts on the path bar: written or pasted there, it is gone to.

use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use qxtui::core::{Id, Ui};
use qxtui::terminal::{Key, KeyEvent, MouseEvent};
use qxtui::widgets::{TextEvent, TextField};

use super::pathbar::PathBar;
use super::places::ShelfKind;
use super::{Files, Msg, resolve, start};
use crate::desktop::uri;

#[cfg(test)]
mod tests;

/// What was last done to the field: a change of its text comes without saying what made it.
enum By {
    Key,
    Paste,
    /// A button went down on it, maybe for its menu, with this selected: the menu's "cut" takes
    /// that out, and what else changes the text is its "paste".
    Button(Option<Range<usize>>),
}

/// The field, while there is one.
pub struct Writing {
    /// The bar it is on.
    pub bar: Id<PathBar>,
    pub field: Id<TextField>,
    /// The folder shown as it was opened.
    from: PathBuf,
    text: String,
    by: By,
    /// What the disk was asked about, until it answers or the text changes.
    asked: Option<PathBuf>,
}

/// The path that `text` means: an address, or a path as one writes it, also in the quotes that a
/// shell wants around it.
fn meant(text: &str, home: &Path, folder: &Path) -> PathBuf {
    let text = text.trim_start();
    let quoted = |quote: char| text.strip_prefix(quote)?.strip_suffix(quote);
    let bare = quoted('\'').or_else(|| quoted('"')).unwrap_or(text);
    uri::to_path(bare).unwrap_or_else(|| start::spelled(bare, home, folder))
}

impl Files {
    /// Turns the path into a field with all of it selected, so that what is typed or pasted
    /// takes its place.
    pub(super) fn write_path(&mut self, ui: &mut Ui<Self>) {
        self.pending = None;
        let bar = self.path_bar(ui);
        if let Some(writing) = self.writing.as_ref().filter(|writing| writing.bar == bar) {
            if let Some(field) = ui.get_mut(writing.field) {
                field.select_all();
            }
            return ui.focus(writing.field);
        }
        self.stop_writing(ui);
        let from = self.tab().folder.path().to_owned();
        // where the trash or the recent files are kept is not for reading
        let text = match self.shelf_kind() {
            Some(ShelfKind::Archive) | None => from.to_string_lossy().into_owned(),
            Some(_) => String::new(),
        };
        let mut field = TextField::new().placeholder("a folder or file");
        field.set_text(&text);
        field.select_all();
        field.keep_focus_on_submit = true;
        let field = PathBar::hold(self, ui, bar, field);
        ui.on(field, |event| {
            Some(match event {
                TextEvent::Changed(text) => Msg::PathText(text),
                TextEvent::Submitted(_) => Msg::PathEnter,
            })
        });
        ui.focus(field);
        self.writing = Some(Writing { bar, field, from, text, by: By::Key, asked: None });
    }

    /// Whether the rows are those of the folder `path` itself: to go there would do nothing.
    pub(super) fn shows_only(&self, path: &Path) -> bool {
        let tab = self.tab();
        tab.folder.path() == path && tab.find.is_none() && tab.usage.is_none()
    }

    /// The path's parts again; the keys go back to the folder if the field had them.
    pub(super) fn stop_writing(&mut self, ui: &mut Ui<Self>) {
        let Some(writing) = self.writing.take() else { return };
        let held = ui.focused() == Some(writing.field.raw());
        ui.remove(writing.field);
        ui.invalidate(writing.bar);
        if held {
            self.focus_folder(ui);
        }
    }

    /// Ends it where the window has gone on to another folder or the other half.
    pub(super) fn sync_writing(&mut self, ui: &mut Ui<Self>) {
        let Some(writing) = &self.writing else { return };
        if writing.from != self.tab().folder.path() || writing.bar != self.path_bar(ui) {
            self.stop_writing(ui);
        }
    }

    /// The field, if it has the keys.
    fn written_in(&mut self, ui: &Ui<Self>) -> Option<&mut Writing> {
        self.writing.as_mut().filter(|writing| ui.focused() == Some(writing.field.raw()))
    }

    /// Takes note of a key before the field gets it.
    pub(super) fn path_key(&mut self, ui: &Ui<Self>, key: &KeyEvent) {
        let pastes = key.ch == '\x16' || (key.ctrl && key.ch.eq_ignore_ascii_case(&'v'));
        if let Some(writing) = self.written_in(ui) {
            writing.by = if key.key == Key::Char && pastes { By::Paste } else { By::Key };
        }
    }

    /// Takes note of a button before anything gets it. One beside the field ends it: the list
    /// takes a press without taking the keys, which would go on into the field.
    pub(super) fn path_pressed(&mut self, ui: &mut Ui<Self>, event: &MouseEvent) {
        let Some(field) = self.writing.as_ref().map(|writing| writing.field) else { return };
        let on = ui.widget_at(self, event.x, event.y);
        if on == Some(field.raw()) {
            let selected = ui.get(field).and_then(TextField::selection);
            if let Some(writing) = &mut self.writing {
                writing.by = By::Button(selected);
            }
        } else if on.is_some() && super::overlay_of(ui, on).is_none() {
            self.stop_writing(ui);
        }
    }

    /// Escape in the field.
    pub(super) fn path_escape(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let left = key.key == Key::Escape && self.written_in(ui).is_some();
        if left {
            self.stop_writing(ui);
        }
        left
    }

    /// The terminal pasted `text`: the field takes it whole, where it has the keys.
    pub(super) fn path_paste(&mut self, ui: &mut Ui<Self>, text: &str) -> bool {
        let Some(writing) = self.written_in(ui) else { return false };
        writing.by = By::Paste;
        ui.paste_into_focused(self, text)
    }

    /// The keyboard went elsewhere: what only lies over the window gives it back.
    pub(super) fn path_left(&mut self, ui: &mut Ui<Self>) {
        if self.written_in(ui).is_none() && super::asked_over(ui).is_none() {
            self.stop_writing(ui);
        }
    }

    /// The text is now `text`. One that was pasted is gone to at once.
    pub(super) fn path_text(&mut self, ui: &Ui<Self>, text: String) {
        let Some(writing) = &mut self.writing else { return };
        writing.asked = None;
        let before = std::mem::replace(&mut writing.text, text);
        let pasted = match &writing.by {
            By::Key => false,
            By::Paste | By::Button(None) => true,
            By::Button(Some(cut)) => {
                let (head, tail) = (before.get(..cut.start), before.get(cut.end..));
                let left = head.zip(tail).map(|(head, tail)| format!("{head}{tail}"));
                left.as_ref() != Some(&writing.text)
            }
        };
        if pasted {
            self.look_for(ui);
        }
    }

    pub(super) fn path_enter(&mut self, ui: &mut Ui<Self>) {
        let Some(writing) = &self.writing else { return };
        // a name that is no text is not the one it is shown as
        let same = writing.text == writing.from.to_string_lossy();
        if same || writing.text.trim().is_empty() {
            self.stop_writing(ui);
        } else {
            self.look_for(ui);
        }
    }

    /// Looks for it off the window's thread: it may be on a mount that does not answer.
    fn look_for(&mut self, ui: &Ui<Self>) {
        let Some(writing) = &self.writing else { return };
        let path = meant(&writing.text, self.home(), self.tab().folder.path());
        let (sender, asked) = (ui.sender(), path.clone());
        std::thread::spawn(move || {
            let found = resolve(&path)
                .and_then(|path| std::fs::metadata(&path).map(|found| (path, found.is_dir())));
            sender.post(Msg::Went(path, found));
        });
        if let Some(writing) = &mut self.writing {
            writing.asked = Some(asked);
        }
    }

    /// What there is at `asked`, which is gone to. What can't be found stays to be put right.
    pub(super) fn went(
        &mut self,
        ui: &mut Ui<Self>,
        asked: &Path,
        found: io::Result<(PathBuf, bool)>,
    ) {
        // the field was left or says something else by now
        if self.writing.as_ref().is_none_or(|writing| writing.asked.as_deref() != Some(asked)) {
            return;
        }
        let (path, folder) = match found {
            Ok(found) => found,
            Err(error) => return ui.toast(format!("{}: {error}", asked.to_string_lossy())),
        };
        self.stop_writing(ui);
        if folder {
            return self.open(ui, path);
        }
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { return };
        self.open(ui, folder.to_owned());
        self.listing_mut().seek(vec![name.to_owned()]);
    }
}
