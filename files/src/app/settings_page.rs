//! The settings page, built from the table of options so that it names none of them, and what
//! a change means for the window that is open.

use qxtui::core::Ui;
use qxtui::widgets::{Prompt, PromptEvent, Setting, SettingsSection, SettingsView};

use super::views::Column;
use super::{Files, Msg, commands, format, path_rows, place_preview, start};
use crate::settings::{OPTIONS, Preview, Settings, Start, Values};

/// Options that do nothing yet: each comes back with what it does.
const NOT_YET: &[&str] = &["git"];

/// The group that ends with the choice of keys, and so has each key after it.
const KEYS: &str = "Behaviour";

#[cfg(test)]
mod tests;

fn value(app: &Files, at: usize) -> String {
    (OPTIONS[at].get)(&app.settings)
}

fn row(app: &Files, at: usize) -> Setting<Files> {
    let option = &OPTIONS[at];
    match (option.values)() {
        Values::Switch => Setting::toggle(
            option.title,
            move |app| value(app, at) == "on",
            move |on| Msg::Set(at, if on { "on" } else { "off" }.to_owned()),
        ),
        Values::Choice(choices) => {
            let (words, said): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
            let get = words.clone();
            Setting::choice(
                option.title,
                said,
                move |app| get.iter().position(|word| *word == value(app, at)).unwrap_or(0),
                move |chosen| Msg::Set(at, words[chosen].to_owned()),
            )
        }
        Values::Number => Setting::number(
            option.title,
            0..=1_000_000,
            move |app| value(app, at).parse().unwrap_or(0),
            move |number| Msg::Set(at, number.to_string()),
        )
        .step(10),
        Values::Text => Setting::action(option.title, "Change…", move || Msg::EditSetting(at))
            .description(value(app, at)),
    }
}

/// A switch for each column a list can have. Their order and widths are for the file.
fn columns() -> Vec<Setting<Files>> {
    let switch = |column: Column| {
        Setting::toggle(
            column.title(),
            move |app: &Files| column.is_in(&app.settings.columns),
            move |_| Msg::Column(column),
        )
    };
    Column::ALL.into_iter().map(switch).collect()
}

impl Files {
    pub fn open_settings(&mut self, ui: &mut Ui<Self>) {
        let mut sections: Vec<(&str, Vec<Setting<Files>>)> = Vec::new();
        for (at, option) in OPTIONS.iter().enumerate() {
            if option.group.is_empty() || NOT_YET.contains(&option.name) {
                continue;
            }
            let rows = if option.name == "columns" { columns() } else { vec![row(self, at)] };
            match sections.last_mut() {
                Some((group, items)) if *group == option.group => items.extend(rows),
                _ => sections.push((option.group, rows)),
            }
        }
        if let Some((_, items)) = sections.iter_mut().find(|(group, _)| *group == KEYS) {
            items.push(Setting::action("Every key", "Change…", || Msg::Commands(true)));
        }
        let sections =
            sections.into_iter().map(|(title, items)| SettingsSection::new(title, items));
        self.page = Some(ui.open(SettingsView::new("Settings", sections.collect())));
    }

    pub fn edit_setting(&mut self, ui: &mut Ui<Self>, at: usize) {
        let prompt = Prompt::new(OPTIONS[at].title, "").text(&value(self, at)).may_be_empty();
        let prompt = ui.open(prompt);
        ui.on(prompt, move |event| match event {
            PromptEvent::Submitted(word) => Some(Msg::Set(at, word.trim().to_owned())),
            _ => None,
        });
    }

    /// Takes a new value, does what it says and writes it down.
    pub fn set(&mut self, ui: &mut Ui<Self>, at: usize, word: &str) {
        let before = self.settings.clone();
        if !(OPTIONS[at].set)(&mut self.settings, word) || self.settings == before {
            return;
        }
        self.start_in(ui, &before);
        let keys = commands::keymap(&self.settings).0;
        self.set_keys(ui, keys);
        let now = self.settings.clone();
        format::set_style(now.sizes, now.dates);
        self.hidden = now.hidden;
        if (before.thumbnails, before.thumbnail_limit) != (now.thumbnails, now.thumbnail_limit) {
            self.pictures.forget();
            self.peeks.forget();
        }
        // another view for all folders is meant for this one too
        self.look_again(before.view == now.view);
        if before.rows != now.rows {
            for bar in self.panes.path.into_iter().chain([self.panes.page_path]) {
                if let Some(style) = ui.style_mut(bar.raw()) {
                    style.height = Some(path_rows(now.rows));
                }
            }
        }
        if before.preview != now.preview {
            let side = now.preview != Preview::Off;
            if side {
                self.beside = now.preview;
                place_preview(ui, self.panes, &now, now.preview);
            }
            self.set_side(ui, side);
        }
        if before.split != now.split {
            self.show_two(ui, now.split);
        }
        if (before.disk_look, before.disk_levels) != (now.disk_look, now.disk_levels) {
            self.picture_disks(ui);
        }
        self.save();
        self.keep_tabs();
        // the page has the texts that are set in words of its own
        if let Some(page) = self.page.and_then(|page| ui.get_mut(page)) {
            for option in OPTIONS.iter().filter(|o| matches!((o.values)(), Values::Text)) {
                let text = (option.get)(&now);
                if text != (option.get)(&before) {
                    page.describe(option.title, text);
                }
            }
        }
    }

    /// A folder to start in and starting in a folder go together: naming one means it, and
    /// where none is named it is the one open now.
    fn start_in(&mut self, ui: &mut Ui<Self>, before: &Settings) {
        let named = !self.settings.start_folder.is_empty();
        if self.settings.start_folder != before.start_folder {
            match (named, self.settings.start) {
                (true, _) => self.settings.start = Start::Folder,
                (false, Start::Folder) => self.settings.start = Start::default(),
                (false, _) => {}
            }
        } else if self.settings.start == Start::Folder && !named {
            let (path, home) = (self.tab().folder.path(), self.home());
            let word = start::written(path, home);
            if Settings::can_hold(&word) && start::spelled(&word, home, home) == path {
                self.settings.start_folder = word;
            } else {
                self.settings.start = before.start;
                ui.toast("The settings file can't hold this folder's name".to_owned());
            }
        }
    }
}
