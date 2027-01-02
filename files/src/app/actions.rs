//! What the right-click menu does beyond the clipboard: a chosen program, archives and
//! permissions.

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use qxtui::core::Ui;
use qxtui::widgets::{
    Picker, PickerEvent, Prompt, PromptEvent, Setting, SettingsSection, SettingsView,
};

use super::jobs::{self, shown};
use super::{Files, Msg, open};
use crate::desktop::apps::{self, Apps};
use crate::desktop::mime::MimeDb;
use crate::ops::Op;

/// The files whose permissions are being changed.
#[derive(Default)]
pub struct Permissions {
    /// Each with its bits as last asked for.
    pub(super) files: Vec<(PathBuf, u16)>,
    /// What is in the folders among them too.
    deep: bool,
}

/// The programs that open the first of some files.
pub struct Programs {
    paths: Vec<PathBuf>,
    mime: String,
    /// Id and name.
    programs: Vec<(String, String)>,
    /// The one picked is to open this type from now on.
    always: bool,
}

const WHO: [(&str, u16); 3] = [("Owner", 6), ("Group", 3), ("Others", 0)];
const WHAT: [(&str, u16); 3] = [("May read", 4), ("May change", 2), ("May run or enter", 1)];

/// Asks the passphrase of the archive called `name`; `then` says what is done with it.
fn ask_secret(ui: &mut Ui<Files>, name: &str, wrong: bool, then: impl Fn(String) -> Msg + 'static) {
    let title = match wrong {
        true => format!("Wrong passphrase for “{name}”"),
        false => format!("Passphrase of “{name}”"),
    };
    let prompt = ui.open(Prompt::new(title, "passphrase").secret());
    ui.on(prompt, move |event| match event {
        PromptEvent::Submitted(word) => Some(then(word.clone())),
        _ => None,
    });
}

impl Files {
    /// Asks which programs there are for the files, off the frame thread.
    pub fn open_with(&mut self, ui: &mut Ui<Self>, always: bool) {
        if self.only_looked_into(ui) {
            return;
        }
        let paths = self.listing().targets();
        let Some(first) = paths.first().cloned() else { return };
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        std::thread::spawn(move || {
            let types = MimeDb::load(&dirs);
            let mime = types.of(&first);
            let installed = Apps::load(&dirs);
            let mut programs = installed.for_mime(&types, &mime);
            // the rest after those made for it: anything may be wanted
            let others = installed.all().into_iter().filter(|app| !app.no_display);
            for app in others {
                if !programs.iter().any(|one| one.id == app.id) {
                    programs.push(app);
                }
            }
            let programs = programs.iter().map(|app| (app.id.clone(), app.name.clone())).collect();
            sender.post(Msg::Programs(Programs { paths, mime, programs, always }));
        });
    }

    pub fn pick_program(&mut self, ui: &mut Ui<Self>, found: Programs) {
        if found.programs.is_empty() {
            ui.toast("No program found");
            return;
        }
        let title = match found.always {
            true => format!("Always open {} with", found.mime),
            false => "Open with".to_owned(),
        };
        let names = found.programs.iter().map(|(_, name)| name.clone()).collect();
        let picker = ui.open(Picker::new(title, names));
        ui.on(picker, move |event| match event {
            PickerEvent::Picked { item, .. } => {
                let id = found.programs[item].0.clone();
                let mime = found.always.then(|| found.mime.clone());
                Some(Msg::With(found.paths.clone(), id, mime))
            }
            _ => None,
        });
    }

    pub fn with_program(
        &mut self,
        ui: &mut Ui<Self>,
        paths: Vec<PathBuf>,
        id: String,
        always: Option<String>,
    ) {
        let (dirs, sender) = (self.env.desktop.clone(), ui.sender());
        std::thread::spawn(move || {
            let kept = always.map_or(Ok(()), |mime| apps::set_default(&dirs, &mime, &id));
            if let Err(error) = kept {
                sender.post(Msg::Say(format!("Not set as the usual program: {error}")));
            }
            if let Err(error) = open::with(&dirs, &id, paths) {
                sender.post(Msg::Say(error));
            }
        });
    }

    pub fn extract_here(&mut self, ui: &mut Ui<Self>) {
        let open = self.tab().folder.path().to_owned();
        for archive in self.archives() {
            // a hit is unpacked where it lies
            let into = archive.parent().map_or_else(|| open.clone(), Path::to_owned);
            self.extract(ui, archive, into, None);
        }
    }

    pub fn extract(
        &mut self,
        ui: &mut Ui<Self>,
        archive: PathBuf,
        into: PathBuf,
        passphrase: Option<OsString>,
    ) {
        self.start(ui, Op::Extract { archive, into, only: Vec::new(), passphrase });
    }

    /// `wrong`: the one given did not open it.
    pub fn ask_passphrase(
        &mut self,
        ui: &mut Ui<Self>,
        archive: PathBuf,
        into: PathBuf,
        only: Vec<PathBuf>,
        wrong: bool,
    ) {
        ask_secret(ui, &shown(&archive), wrong, move |word| {
            Msg::Unlock(archive.clone(), into.clone(), only.clone(), word)
        });
    }

    /// The same for an archive that does not even say what it holds.
    pub(super) fn ask_names(&mut self, ui: &mut Ui<Self>, archive: PathBuf, wrong: bool) {
        ask_secret(ui, &shown(&archive), wrong, move |word| Msg::Names(archive.clone(), word));
    }

    pub fn ask_compress(&mut self, ui: &mut Ui<Self>) {
        if self.only_looked_into(ui) {
            return;
        }
        let sources = self.listing().targets_whole();
        let folder = match sources.first().and_then(|first| first.parent()) {
            Some(folder) if self.tab().find.is_some() => folder.to_owned(),
            _ => self.place(),
        };
        let name = match sources.as_slice() {
            [] => return,
            // a folder's dot is part of its name, not an ending
            [one] if !self.is_folder(one) => {
                one.file_stem().unwrap_or_default().to_string_lossy().into_owned()
            }
            [one] => shown(one),
            _ => folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        };
        let within = self.said_of(&folder).map_or_else(String::new, |said| format!("{said} "));
        let title = format!("Compress into {within}(.zip, .7z, .tar.gz, .tar.zst)");
        let prompt = ui.open(Prompt::new(title, "name").text(&format!("{name}.zip")));
        ui.on(prompt, move |event| match event {
            PromptEvent::Submitted(name) => {
                Some(Msg::Compress(sources.clone(), folder.clone(), name.clone()))
            }
            _ => None,
        });
    }

    pub fn compress(
        &mut self,
        ui: &mut Ui<Self>,
        sources: Vec<PathBuf>,
        folder: &Path,
        name: &str,
    ) {
        if name.contains('/') {
            ui.toast("A name cannot hold a /");
            return;
        }
        self.start(ui, Op::Compress { sources, archive: folder.join(name) });
    }

    pub fn open_permissions(&mut self, ui: &mut Ui<Self>) {
        if self.only_looked_into(ui) {
            return;
        }
        let listing = self.listing();
        let Some(shown) = &listing.shown else { return };
        let targets = listing.targets();
        let files: Vec<_> = shown
            .iter()
            .filter(|entry| !entry.link)
            .filter_map(|entry| Some((shown.path_of(&entry), entry.facts?.mode)))
            .filter(|(path, _)| targets.contains(path))
            .collect();
        if files.is_empty() {
            ui.toast("No permissions to change here: a link has none of its own");
            return;
        }
        let title = match files.as_slice() {
            [(one, _)] => format!("Permissions of “{}”", jobs::shown(one)),
            many => format!("Permissions of {} items", many.len()),
        };
        self.permissions = Permissions { files, ..Permissions::default() };
        let mut sections: Vec<_> = WHO
            .iter()
            .map(|&(who, shift)| {
                let toggles = WHAT.iter().map(|&(what, bit)| {
                    let bit = bit << shift;
                    Setting::toggle(
                        what,
                        move |app: &Files| {
                            app.permissions.files.iter().all(|(_, mode)| mode & bit != 0)
                        },
                        move |on| Msg::Permit(bit, on),
                    )
                });
                SettingsSection::new(who, toggles.collect())
            })
            .collect();
        let deep = Setting::toggle(
            "What is inside folders too",
            |app: &Files| app.permissions.deep,
            Msg::Deep,
        );
        sections.push(SettingsSection::new("Folders", vec![deep]));
        let mut page = SettingsView::new(title, sections);
        // a handful of switches: nothing to search for
        page.search = false;
        ui.open(page);
    }

    pub fn set_deep(&mut self, deep: bool) {
        self.permissions.deep = deep;
    }

    /// Gives or takes one bit: a job of its own, so each can be undone.
    pub fn permit(&mut self, ui: &mut Ui<Self>, bit: u16, on: bool) {
        for (_, mode) in &mut self.permissions.files {
            *mode = if on { *mode | bit } else { *mode & !bit };
        }
        let paths = self.permissions.files.iter().map(|(path, _)| path.clone()).collect();
        let (set, clear) = if on { (u32::from(bit), 0) } else { (0, u32::from(bit)) };
        let op = Op::SetMode { paths, set, clear, recursive: self.permissions.deep };
        self.change_mode(ui, op, None);
    }

    /// Starts a change of permissions, or has it wait for the one that runs: two at once would
    /// read a mode before the other has written it.
    pub(super) fn change_mode(
        &mut self,
        ui: &mut Ui<Self>,
        op: Op,
        then_runs: Option<(PathBuf, bool)>,
    ) {
        if self.jobs.iter().any(|job| job.permitting) {
            self.mode_changes.push_back((op, then_runs));
        } else {
            self.start(ui, op);
            if let Some(job) = self.jobs.last_mut() {
                job.then_runs = then_runs;
            }
        }
    }

    /// A change of permissions is over: the next one, or a look at what the files now have.
    pub fn permitted(&mut self, ui: &mut Ui<Self>, stopped: bool) {
        if stopped && !self.mode_changes.is_empty() {
            self.mode_changes.clear();
            ui.toast("The changes waiting after it were dropped");
        }
        if let Some((next, then_runs)) = self.mode_changes.pop_front() {
            self.change_mode(ui, next, then_runs);
            return;
        }
        let paths: Vec<PathBuf> =
            self.permissions.files.iter().map(|(path, _)| path.clone()).collect();
        let sender = ui.sender();
        std::thread::spawn(move || {
            let mode = |path: PathBuf| {
                let found = std::fs::symlink_metadata(&path).ok()?;
                Some((path, (found.permissions().mode() & 0o7777) as u16))
            };
            sender.post(Msg::Modes(paths.into_iter().filter_map(mode).collect()));
        });
    }

    pub fn modes_are(&mut self, modes: Vec<(PathBuf, u16)>) {
        // a change made since is not in them yet
        if self.jobs.iter().any(|job| job.permitting) {
            return;
        }
        for (path, mode) in &mut self.permissions.files {
            if let Some((_, is)) = modes.iter().find(|(of, _)| of == path) {
                *mode = *is;
            }
        }
    }

    fn is_folder(&self, path: &Path) -> bool {
        let shown = self.listing().shown.as_ref();
        shown.is_some_and(|shown| {
            shown.iter().any(|entry| entry.is_folder() && shown.path_of(&entry) == path)
        })
    }

    /// Those of the marked files that are archives.
    pub fn archives(&self) -> Vec<PathBuf> {
        let mut paths = self.listing().targets();
        // what lies in an archive is not on the disk to be unpacked
        paths.retain(|path| !self.is_folder(path) && !self.in_archive());
        paths.retain(|path| {
            path.file_name().is_some_and(|name| {
                super::kind::Kind::of(crate::read::Kind::File, name) == super::kind::Kind::Archive
            })
        });
        paths
    }
}
