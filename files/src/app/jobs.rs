//! The file operations under way: started here, their questions asked, their news taken in.

use std::cmp::Reverse;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use qxtui::core::{Id, Ui, WidgetId};
use qxtui::widgets::{Modal, ModalEvent, Prompt, PromptEvent};

use super::places::ShelfKind;
use super::{Files, Msg, disk, format, model};
use crate::ops::{self, Answer, Conflict, Control, Event, New, Op, Progress, Side, Step, Summary};

pub struct Job {
    id: u64,
    control: Control,
    pub progress: Progress,
    verb: &'static str,
    /// The question on screen.
    asking: Option<Id<Modal<Files>>>,
    answers: Vec<Option<Answer>>,
    for_all: bool,
    /// The folder whose new names are picked once it is done.
    into: Option<PathBuf>,
    /// The folders it takes from or puts into.
    touched: Vec<PathBuf>,
    /// A tab touched after this keeps its cursor and marks.
    since: u64,
    /// An archive being unpacked and where to, in case it asks for a passphrase.
    sealed: Option<(PathBuf, PathBuf, Vec<PathBuf>)>,
    /// It was given a passphrase.
    tried: bool,
    /// It was stopped to ask for the passphrase.
    locked: bool,
    /// It changes permissions: the next such change waits for it.
    pub permitting: bool,
    /// What is run once it is done, and whether in a terminal.
    pub then_runs: Option<(PathBuf, bool)>,
}

impl Job {
    /// "Copying · 45% · 120 MB/s".
    pub fn said(&self) -> String {
        let done = &self.progress;
        let mut said = self.verb.to_owned();
        if let Some(of_100) = done.bytes_done.saturating_mul(100).checked_div(done.bytes_total) {
            said += &format!(" · {of_100}%");
        }
        if done.speed > 0 {
            said += &format!(" · {}/s", format::size(done.speed));
        }
        said
    }
}

/// What the job put in `folder`, under the names it got there.
fn put_in(folder: &Path, steps: &[Step]) -> Vec<OsString> {
    let put = steps.iter().filter_map(|step| match step {
        Step::Moved { to, .. } => Some(to),
        Step::Created(path) | Step::Made { path, .. } => Some(path),
        _ => None,
    });
    let here = put.filter(|path| path.parent() == Some(folder));
    here.filter_map(|path| path.file_name().map(OsStr::to_os_string)).collect()
}

pub(super) fn is_locked(error: &str) -> bool {
    ["assphrase", "Wrong password", "encrypted"].iter().any(|why| error.contains(why))
}

pub fn shown(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

impl Files {
    pub fn start(&mut self, ui: &mut Ui<Self>, op: Op) {
        let permitting = matches!(op, Op::SetMode { .. });
        let (verb, into) = match &op {
            Op::Copy { into, .. } => ("Copying", Some(into.clone())),
            Op::Move { into, .. } => ("Moving", Some(into.clone())),
            Op::Trash(_) => ("Moving to the trash", None),
            Op::Delete(_) => ("Deleting", None),
            Op::Rename(renames) => {
                let folder = renames.first().and_then(|(from, _)| from.parent());
                ("Renaming", folder.map(Path::to_owned))
            }
            Op::Make { path, .. } => ("Making", path.parent().map(Path::to_owned)),
            Op::Replay(_) => ("Undoing", None),
            Op::Extract { into, .. } => ("Unpacking", Some(into.clone())),
            Op::Compress { archive, .. } => ("Compressing", archive.parent().map(Path::to_owned)),
            Op::SetMode { .. } => ("Changing permissions", None),
            Op::Resume(job) => ("Resuming", Some(job.into.clone())),
            _ => ("Working", None),
        };
        let sealed = match &op {
            Op::Extract { archive, into, only, .. } => {
                Some((archive.clone(), into.clone(), only.clone()))
            }
            _ => None,
        };
        let tried = matches!(&op, Op::Extract { passphrase: Some(_), .. });
        self.last_job += 1;
        let id = self.last_job;
        let control = Control::default();
        let touched = disk::touched_by(&op);
        self.jobs.push(Job {
            touched,
            id,
            control: control.clone(),
            progress: Progress::default(),
            verb,
            asking: None,
            answers: Vec::new(),
            for_all: false,
            into,
            sealed,
            tried,
            locked: false,
            permitting,
            then_runs: None,
            since: model::tick(),
        });
        let (sender, dirs) = (ui.sender(), self.env.ops.clone());
        // a thread of its own: a job may wait on a question for as long as it likes
        std::thread::spawn(move || {
            let news = sender.clone();
            let summary = ops::run(op, &dirs, &control, |event| news.post(Msg::Job(id, event)));
            sender.post(Msg::Done(id, summary));
        });
    }

    pub fn job_news(&mut self, ui: &mut Ui<Self>, id: u64, event: Event) {
        let Some(at) = self.jobs.iter().position(|job| job.id == id) else { return };
        match event {
            Event::Progress(progress) => self.jobs[at].progress = progress,
            Event::Conflict(conflict) => self.ask_conflict(ui, at, &conflict),
            Event::Problem { error, .. } if self.jobs[at].sealed.is_some() && is_locked(&error) => {
                // no retry or skip helps: stop, and ask what opens it
                self.jobs[at].locked = true;
                self.jobs[at].control.answer(Answer::Cancel, false);
            }
            Event::Problem { path, error } => {
                let modal = Modal::new(format!("“{}” failed", shown(&path)))
                    .line(error)
                    .chip("Retry")
                    .chip("Skip")
                    .chip("Stop");
                let answers = vec![Some(Answer::Retry), Some(Answer::Skip), Some(Answer::Cancel)];
                self.ask(ui, at, modal, answers);
            }
        }
    }

    fn ask_conflict(&mut self, ui: &mut Ui<Self>, at: usize, conflict: &Conflict) {
        let told = |what: &str, side: &Side| {
            let mut said = format!("{what}: {}", format::size(side.len));
            if let Some(time) = side.modified {
                said += &format!(", {}", format::date(time, std::time::SystemTime::now()));
            }
            said
        };
        let folder = conflict.to.path.parent().map(shown).unwrap_or_default();
        let mut modal = Modal::new(format!("“{}” is already there", shown(&conflict.to.path)))
            .line(format!("in {folder}"))
            .line(told("Coming", &conflict.from))
            .line(told("There now", &conflict.to))
            .chip("Keep both")
            .chip("Replace")
            .chip("Skip");
        let mut answers = vec![Some(Answer::KeepBoth), Some(Answer::Replace), Some(Answer::Skip)];
        if conflict.folders {
            modal = modal.chip("Merge");
            answers.push(Some(Answer::Merge));
        }
        modal = modal.chip("Stop").chip("For all: no");
        answers.extend([Some(Answer::Cancel), None]);
        self.ask(ui, at, modal, answers);
    }

    fn ask(
        &mut self,
        ui: &mut Ui<Self>,
        at: usize,
        modal: Modal<Self>,
        answers: Vec<Option<Answer>>,
    ) {
        let job = &mut self.jobs[at];
        let id = job.id;
        // said of the question before, not of this one
        job.for_all = false;
        let modal = ui.open(modal);
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(chip) => Some(Msg::Answer(id, Some(chip))),
            ModalEvent::Dismissed => Some(Msg::Answer(id, None)),
            ModalEvent::Moved => None,
        });
        (job.asking, job.answers) = (Some(modal), answers);
    }

    pub fn answer(&mut self, ui: &mut Ui<Self>, id: u64, chip: Option<usize>) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else { return };
        let answer = match chip {
            // Escape: nothing is overwritten and the job goes on; stopping it has its own button
            None => {
                job.for_all = false;
                Answer::Skip
            }
            Some(chip) => match job.answers.get(chip) {
                Some(Some(answer)) => *answer,
                // the one button that is no answer turns "for all" on and off
                Some(None) => {
                    job.for_all = !job.for_all;
                    let label = if job.for_all { "For all: yes" } else { "For all: no" };
                    if let Some(modal) = job.asking.and_then(|id| ui.get_mut(id)) {
                        modal.chips[chip] = label.to_owned();
                    }
                    return;
                }
                None => return,
            },
        };
        job.control.answer(answer, job.for_all);
        if let Some(modal) = job.asking.take() {
            ui.close(modal);
        }
    }

    pub fn job_done(&mut self, ui: &mut Ui<Self>, id: u64, summary: Summary) {
        let Some(at) = self.jobs.iter().position(|job| job.id == id) else { return };
        let job = self.jobs.remove(at);
        if let Some(modal) = job.asking {
            ui.close(modal);
        }
        let locked = job.locked || summary.failed.iter().any(|(_, error)| is_locked(error));
        if let Some((archive, into, only)) = job.sealed.filter(|_| locked) {
            self.ask_passphrase(ui, archive, into, only, job.tried);
        } else if let Some((path, error)) = summary.failed.first() {
            let more = summary.failed.len() - 1;
            let others = if more > 0 { format!(" (and {more} more)") } else { String::new() };
            ui.toast(format!("{}: {error}{others}", shown(path)));
        }
        if job.permitting {
            self.permitted(ui, summary.cancelled);
        }
        let allowed = !summary.cancelled && summary.failed.is_empty();
        if let Some((path, in_terminal)) = job.then_runs.filter(|_| allowed) {
            self.run_marked(ui, path, in_terminal);
        }
        let mut touched = job.touched;
        touched.extend(disk::touched_in(summary.record.steps()));
        self.recount(&touched);
        self.weigh_drives(ui);
        let made = job.into.map(|folder| {
            let names = put_in(&folder, summary.record.steps());
            (folder, names)
        });
        let moved: Vec<(PathBuf, PathBuf)> = summary
            .record
            .steps()
            .iter()
            .filter_map(|step| match step {
                Step::Moved { from, to } => Some((from.clone(), to.clone())),
                _ => None,
            })
            .collect();
        self.history.add(summary.record);
        self.find_changed(ui, &moved);
        self.load_shelves(ui);
        self.each_half(|app, at| {
            let tab = &mut app.tabs[at];
            if let Some((folder, names)) = &made
                && !names.is_empty()
                && tab.folder_listing().touched() < job.since
                && let Some(names) = tab.sought(folder, names)
            {
                tab.folder_listing().seek_made(names);
            }
            // where the disk doesn't tell of changes itself
            if tab.folder_listing().shown.as_ref().is_some_and(|shown| !shown.live) {
                tab.refresh();
            }
        });
    }

    pub fn undo(&mut self, ui: &mut Ui<Self>, again: bool) {
        // the history's last is the job before the one on screen
        if !self.jobs.is_empty() {
            let what = if again { "redoing" } else { "undoing" };
            ui.toast(format!("Wait for the job to end before {what}"));
            return;
        }
        let (name, op) = match again {
            false => (self.history.undo_name(), self.history.undo()),
            true => (self.history.redo_name(), self.history.redo()),
        };
        match (name, op) {
            (Some(name), Some(op)) => {
                let verb = if again { "Redoing" } else { "Undoing" };
                ui.toast(format!("{verb} the {name}"));
                self.start(ui, op);
            }
            _ => ui.toast(if again { "Nothing to redo" } else { "Nothing to undo" }),
        }
    }

    /// Asks about the first of the jobs that were cut off.
    pub fn offer(&mut self, ui: &mut Ui<Self>) {
        let Some(job) = self.cut_off.first() else { return };
        let what = if job.moving { "Moving" } else { "Copying" };
        let items = match job.sources.as_slice() {
            [one] => format!("“{}”", shown(one)),
            many => format!("{} items", many.len()),
        };
        let modal = ui.open(
            Modal::new(format!("{what} {items} was cut off"))
                .line(format!("into {}", job.into.to_string_lossy()))
                .chip("Finish it")
                .chip("Later")
                .chip("Forget it"),
        );
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(chip) => Some(Msg::Offered(modal, Some(chip))),
            ModalEvent::Dismissed => Some(Msg::Offered(modal, None)),
            ModalEvent::Moved => None,
        });
    }

    pub fn offered(&mut self, ui: &mut Ui<Self>, modal: Id<Modal<Self>>, chip: Option<usize>) {
        ui.close(modal);
        if self.cut_off.is_empty() {
            return;
        }
        let job = self.cut_off.remove(0);
        match chip {
            Some(0) => self.start(ui, Op::Resume(job)),
            Some(2) => job.forget(),
            _ => {}
        }
        self.offer(ui);
    }

    /// Quits, but asks first while a job runs: it would stop half way.
    pub fn quit(&mut self, ui: &mut Ui<Self>) {
        #[cfg(test)]
        {
            self.asked_to_quit += 1;
        }
        if self.jobs.is_empty() {
            ui.quit();
            return;
        }
        let jobs: Vec<String> = self.jobs.iter().map(Job::said).collect();
        let noted = self.jobs.iter().all(|job| job.progress.noted);
        let after = match noted {
            true => "A copy or move can be finished at the next start.",
            false => "What has not yet been noted down will be forgotten.",
        };
        let modal = ui.open(
            Modal::new("Quit while this is running?")
                .line(jobs.join(", "))
                .line(after)
                .chip("Stay")
                .chip("Quit"),
        );
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(1) => Some(Msg::Quit),
            ModalEvent::Chip(_) => Some(Msg::Close(modal)),
            _ => None,
        });
    }

    /// Cut or copy: held until pasted.
    pub fn hold(&mut self, ui: &mut Ui<Self>, cut: bool) {
        // what is cut out of the trash would leave its note behind
        if cut && self.shelf_kind() == Some(ShelfKind::Trash) {
            ui.toast("Put it back, or copy it out");
            return;
        }
        if self.in_archive() {
            if cut {
                self.only_looked_into(ui);
            } else {
                self.hold_inside(ui);
            }
            return;
        }
        let paths = match self.viewed_without_a_row(ui) {
            Some(path) => vec![path],
            None => self.listing().targets_whole(),
        };
        if paths.is_empty() {
            return;
        }
        let what = match paths.as_slice() {
            [one] => format!("“{}”", shown(one)),
            many => format!("{} items", many.len()),
        };
        let done = if cut { "Cut" } else { "Copied" };
        ui.toast(format!("{done} {what}{}", self.paste_with(ui)));
        self.held = paths.into_iter().collect();
        self.held_inside = None;
        self.cut = cut;
    }

    pub fn paste(&mut self, ui: &mut Ui<Self>) {
        if self.tab().shelf.is_some() {
            ui.toast("Paste into a folder");
            return;
        }
        if self.tab().find.is_some() {
            ui.toast("Paste into a folder, not among search results");
            return;
        }
        if self.held_inside.is_some() {
            let into = self.place();
            return self.paste_inside(ui, into);
        }
        if self.held.is_empty() {
            ui.toast("Nothing to paste");
            return;
        }
        let mut sources: Vec<PathBuf> = self.held.iter().cloned().collect();
        // what is in another of them before that, which may be a link and the only way to it
        sources.sort_by_cached_key(|path| (Reverse(path.components().count()), path.clone()));
        let into = self.place();
        if self.cut {
            self.held.clear();
            self.start(ui, Op::Move { sources, into });
        } else {
            self.start(ui, Op::Copy { sources, into });
        }
    }

    pub fn trash(&mut self, ui: &mut Ui<Self>) {
        // on a shelf the rows are not files to throw away, whichever way it is asked
        if self.tab().shelf.is_some() {
            return self.shelf_delete(ui);
        }
        let paths = self.listing().targets_whole();
        self.trash_these(ui, paths, self.settings.ask_trash);
    }

    /// Moves these to the trash, after asking if `ask` says so.
    pub fn trash_these(
        &mut self,
        ui: &mut Ui<Self>,
        paths: Vec<PathBuf>,
        ask: bool,
    ) -> Option<WidgetId> {
        if paths.is_empty() {
            return None;
        }
        if !ask {
            self.listing_mut().clear();
            self.start(ui, Op::Trash(paths));
            return None;
        }
        let what = match paths.as_slice() {
            [one] => format!("“{}”", shown(one)),
            many => format!("{} items", many.len()),
        };
        let modal =
            ui.open(Modal::new(format!("Move {what} to the trash?")).chip("Move").chip("Keep"));
        let mut paths = Some(paths);
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(0) => paths.take().map(|paths| Msg::TrashNow(modal, paths)),
            ModalEvent::Chip(_) => Some(Msg::Close(modal)),
            _ => None,
        });
        Some(modal.into())
    }

    /// Asks before what cannot be undone.
    pub fn delete(&mut self, ui: &mut Ui<Self>) {
        if self.tab().shelf.is_some() {
            return self.shelf_delete(ui);
        }
        let paths = self.listing().targets_whole();
        self.ask_delete(ui, paths, Vec::new());
    }

    /// The question before these are deleted for good, with what is `told` of them.
    pub(super) fn ask_delete(
        &mut self,
        ui: &mut Ui<Self>,
        paths: Vec<PathBuf>,
        told: Vec<String>,
    ) -> Option<WidgetId> {
        let what = match paths.as_slice() {
            [] => return None,
            [one] => format!("“{}”", shown(one)),
            many => format!("{} items", many.len()),
        };
        let modal = Modal::new(format!("Delete {what} for good?"));
        let modal = told.into_iter().fold(modal, Modal::line);
        let modal = ui.open(modal.line("This cannot be undone.").chip("Keep").chip("Delete"));
        let mut paths = Some(paths);
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(1) => paths.take().map(|paths| Msg::Delete(Some(modal), paths)),
            ModalEvent::Chip(_) => Some(Msg::Close(modal)),
            _ => None,
        });
        Some(modal.into())
    }

    pub fn rename(&mut self, ui: &mut Ui<Self>) {
        if self.only_looked_into(ui) {
            return;
        }
        if self.shelf_kind() == Some(ShelfKind::Trash) {
            ui.toast("Put it back first");
            return;
        }
        let listing = self.listing();
        let targets = listing.targets();
        if targets.len() > 1 {
            return self.rename_many(ui, targets);
        }
        let Some(from) = targets.into_iter().next() else { return };
        let Some(old) = from.file_name() else { return };
        let old = old.to_string_lossy().into_owned();
        let prompt = ui.open(Prompt::new("Rename", "name").text(&old));
        ui.on(prompt, move |event| match event {
            // a name that is no text stays as it is unless another is typed
            PromptEvent::Submitted(new) if *new != old => {
                Some(Msg::Renamed(from.clone(), new.clone()))
            }
            _ => None,
        });
    }

    pub fn make(&mut self, ui: &mut Ui<Self>, folder: bool) {
        if self.tab().shelf.is_some() {
            ui.toast("Make it in a folder");
            return;
        }
        if self.tab().find.is_some() {
            ui.toast("Make it in a folder, not among search results");
            return;
        }
        let into = self.place();
        let within = self.said_of(&into).map_or_else(String::new, |said| format!(" in {said}"));
        let title = match folder {
            true => format!("New folder{within}"),
            false => format!("New file{within} (end with / for a folder)"),
        };
        let prompt = ui.open(Prompt::new(title, "name"));
        ui.on(prompt, move |event| match event {
            PromptEvent::Submitted(name) => Some(Msg::Made(into.clone(), name.clone(), folder)),
            _ => None,
        });
    }

    pub fn renamed(&mut self, ui: &mut Ui<Self>, from: PathBuf, new: String) {
        if new.contains('/') {
            ui.toast("A name cannot hold a /");
            return;
        }
        self.start(ui, Op::Rename(vec![(from, new.into())]));
    }

    pub fn made(&mut self, ui: &mut Ui<Self>, into: &Path, name: &str, folder: bool) {
        let bare = name.strip_suffix('/');
        let folder = folder || bare.is_some();
        let name = bare.unwrap_or(name);
        if name.is_empty() || OsStr::new(name).as_bytes().contains(&b'/') {
            ui.toast("A name cannot hold a /");
            return;
        }
        let what = if folder { New::Folder } else { New::File };
        self.start(ui, Op::Make { path: into.join(name), what });
    }
}
