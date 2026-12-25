//! What was done to the clips, and the projects: several clips in one, with a
//! card of its own among them. Both are written down as they change
//! (`services/xlip/note.rs`) and are there again after the shell was started
//! anew.

use std::collections::HashSet;

use super::*;
use crate::services::xlip::level::Loud;
use crate::services::xlip::note::{self, Note, Writer};
use crate::services::xlip::shots::Shot;

/// The clip a project was begun with, which it has its size from.
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub clip: PathBuf,
    pub own: Source,
    /// When it was changed last, in seconds since 1970.
    pub saved: u64,
}

/// A project goes by its file, and is called what that is.
#[derive(Default)]
pub struct Works {
    dir: Option<PathBuf>,
    writer: Writer,
    /// What is to be made of each clip and each project.
    pub edits: HashMap<PathBuf, Edit>,
    pub past: HashMap<PathBuf, Past>,
    pub projects: HashMap<PathBuf, Base>,
    /// What each clip was as that was written.
    were: HashMap<PathBuf, Source>,
    /// Those that are not written down as they are now.
    changed: HashSet<PathBuf>,
    /// Those that have less than what is written of them, as some of their
    /// files are not there: that stays written until the user changes them.
    lacking: HashSet<PathBuf>,
    /// A project cannot be read, so nobody knows which clips it needs.
    unread: bool,
}

/// The clips that projects are made of.
pub struct Needed {
    all: bool,
    clips: HashSet<PathBuf>,
}

impl Needed {
    pub fn has(&self, clip: &Path) -> bool {
        self.all || self.clips.contains(clip)
    }
}

impl Works {
    /// All that lies in `dir`.
    pub fn load(dir: Option<PathBuf>) -> Self {
        let mut works = Works { dir: dir.clone(), ..Works::default() };
        let Some(dir) = dir else { return works };
        for found in note::read(&dir.join(note::CLIPS)) {
            let Some(Note { clip, own, edit }) = found.note else { continue };
            works.were.insert(clip.clone(), own);
            works.edits.insert(clip, edit);
        }
        for found in note::read(&dir.join(note::PROJECTS)) {
            let Some(Note { clip, own, edit }) = found.note else {
                eprintln!("xiq: xlip cannot read {}: no clip is deleted by the rules", found.file.display());
                works.unread = true;
                continue;
            };
            let saved = found.written.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            if !edit.is_none(&own) {
                works.edits.insert(found.file.clone(), edit);
            }
            works.projects.insert(found.file, Base { clip, own, saved });
        }
        works
    }

    pub fn base(&self, path: &Path) -> Option<&Base> {
        self.projects.get(path)
    }

    pub fn needed(&self) -> Needed {
        let shots = |path: &PathBuf| self.edits.get(path).into_iter().flat_map(|e| &e.shots).map(|s| s.path.clone());
        Needed { all: self.unread, clips: self.projects.iter().flat_map(|(path, base)| shots(path).chain([base.clip.clone()])).collect() }
    }

    /// How many projects have the clip in them.
    pub fn with(&self, clip: &Path) -> usize {
        self.projects.iter().filter(|(path, base)| base.clip == clip || self.edits.get(*path).is_some_and(|e| e.shots.iter().any(|s| s.path == clip))).count()
    }

    /// How many clips are in the project.
    pub fn clips(&self, project: &Path) -> usize {
        let Some(edit) = self.edits.get(project).filter(|e| !e.shots.is_empty()) else { return 1 };
        edit.shots.iter().map(|s| &s.path).collect::<HashSet<_>>().len()
    }

    /// The projects as they are listed among the clips: those of which
    /// anything is there.
    pub fn cards(&self) -> Vec<Kept> {
        let there = |path: &Path, base: &Base| base.clip.exists() || self.edits.get(path).is_some_and(|e| !e.shots.is_empty());
        let card = |(path, base): (&PathBuf, &Base)| Kept { path: path.clone(), saved: base.saved, project: true, ..Kept::default() };
        // (Tests have clips that are no files.)
        self.projects.iter().filter(|(path, base)| cfg!(test) || there(path, base)).map(card).collect()
    }

    /// What is made of a clip or a project is `edit` now; `None`: nothing.
    pub fn set(&mut self, path: PathBuf, edit: Option<Edit>) {
        self.lacking.remove(&path);
        self.changed.insert(path.clone());
        match edit {
            Some(edit) => drop(self.edits.insert(path, edit)),
            None => drop(self.edits.remove(&path)),
        }
    }

    /// A project of what was done to the clip at `clip` so far, called `name`.
    pub fn begin(&mut self, clip: &Path, own: &Source, name: &str) -> PathBuf {
        let dir = self.dir.clone().unwrap_or_default().join(note::PROJECTS);
        let name = format!("{name} {}", stamp());
        let names = std::iter::once(format!("{name}.json")).chain((2..).map(|n| format!("{name} ({n}).json")));
        let free = |p: &PathBuf| !p.exists() && !self.projects.contains_key(p);
        let path = names.map(|n| dir.join(n)).find(free).unwrap_or_else(|| dir.join(&name));
        self.projects.insert(path.clone(), Base { clip: clip.into(), own: own.clone(), saved: wallpaper::unix_now() });
        if let Some(edit) = self.edits.get(clip).cloned() {
            self.edits.insert(path.clone(), edit);
        }
        if let Some(past) = self.past.get(clip).cloned() {
            self.past.insert(path.clone(), past);
        }
        self.changed.insert(path.clone());
        path
    }

    /// A project of one clip alone is none: what was done to it is the
    /// clip's. Not the one that is `open`: what was taken out of it can still
    /// be put back; nor one whose others are only not there. True if there was
    /// one.
    pub fn end_single(&mut self, open: Option<&Path>) -> bool {
        let single = |path: &PathBuf| Some(path.as_path()) != open && !self.lacking.contains(path) && self.edits.get(path).is_none_or(|e| e.shots.is_empty());
        // (Of those, that of a clip something else was done to stays.)
        let mine = |path: &PathBuf, base: &Base| match (self.edits.get(path), self.edits.get(&base.clip)) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => true,
        };
        let ended: Vec<(PathBuf, PathBuf)> = self.projects.iter().filter(|(p, b)| single(p) && mine(p, b)).map(|(p, b)| (p.clone(), b.clip.clone())).collect();
        for (path, clip) in &ended {
            let past = self.past.remove(path);
            if let Some(edit) = self.edits.remove(path).filter(|_| !self.edits.contains_key(clip)) {
                self.set(clip.clone(), Some(edit));
                self.past.extend(past.map(|p| (clip.clone(), p)));
            }
            self.projects.remove(path);
            self.changed.insert(path.clone());
        }
        !ended.is_empty()
    }

    /// The clip or project is deleted, with what was done to it.
    pub fn forget(&mut self, path: &Path) {
        // (A project that had it is one without it from now on.)
        let whole = self.projects.keys().filter(|p| !self.lacking.contains(*p));
        let had: Vec<PathBuf> = whole.filter(|p| self.edits.get(*p).is_some_and(|e| e.shots.iter().any(|s| s.path == path))).cloned().collect();
        self.changed.extend(had);
        self.projects.remove(path);
        self.past.remove(path);
        self.were.remove(path);
        self.set(path.into(), None);
    }

    /// The clip or project has another name now, also where it is in others.
    pub fn renamed(&mut self, from: &Path, to: &Path) {
        if let Some(edit) = self.edits.remove(from) {
            self.edits.insert(to.into(), edit);
        }
        if let Some(past) = self.past.remove(from) {
            self.past.insert(to.into(), past);
        }
        if let Some(were) = self.were.remove(from) {
            self.were.insert(to.into(), were);
        }
        if let Some(base) = self.projects.remove(from) {
            self.projects.insert(to.into(), base);
        }
        self.changed.extend([from.into(), to.into()]);
        for (path, base) in self.projects.iter_mut().filter(|(_, b)| b.clip == from) {
            base.clip = to.into();
            self.changed.insert(path.clone());
        }
        for (path, edit) in &mut self.edits {
            if edit.shots.iter().any(|s| s.path == from) {
                edit.renamed(from, to);
                self.changed.insert(path.clone());
            }
        }
        for edit in self.past.values_mut().flat_map(|p| p.all()) {
            edit.renamed(from, to);
        }
    }

    /// The clip at `path` turns out to be `of`. What was done to another file
    /// of that name does not fit it.
    pub fn is(&mut self, path: &Path, of: &Source) {
        if self.were.remove(path).is_some_and(|were| were != *of) {
            self.edits.remove(path);
        }
    }

    /// What each edited clip is, for when nobody looks at them any more.
    pub fn know(&mut self, own: impl Fn(&Path) -> Option<Source>) {
        let known = self.edits.keys().filter(|p| !self.projects.contains_key(*p)).filter_map(|p| Some((p.clone(), own(p)?)));
        self.were.extend(known);
    }

    /// What the clip at `path` was when it was last looked at.
    pub fn was(&self, path: &Path) -> Option<&Source> {
        self.were.get(path)
    }

    /// Nothing is made of a file that is gone. That is not written down: it
    /// may be on a disk that is only not there now.
    pub fn let_go_of_gone(&mut self) {
        let mut there: HashMap<PathBuf, bool> = HashMap::new();
        let mut gone = |path: &Path| !*there.entry(path.into()).or_insert_with(|| path.exists());
        let mut lost = Vec::new();
        for (path, edit) in &mut self.edits {
            let base = self.projects.get_mut(path);
            let clip = base.as_ref().map_or(path, |b| &b.clip).clone();
            let missing: HashSet<PathBuf> = edit.shots.iter().map(|s| &s.path).chain(edit.songs.iter().map(|s| &s.path)).filter(|p| gone(p)).cloned().collect();
            if !missing.is_empty() {
                edit.songs.retain(|s| !missing.contains(&s.path));
                edit.without(&clip, |p| missing.contains(p));
                self.lacking.insert(path.clone());
                lost.push(path.clone());
            }
            // It is of another size, if that was of the one that is gone.
            if let (Some(base), Some(first)) = (base.filter(|b| gone(&b.clip)), edit.shots.first()) {
                (base.clip, base.own) = (first.path.clone(), (*first.of).clone());
            }
        }
        self.past.retain(|path, past| !lost.contains(path) && !past.all().any(|e| e.shots.iter().any(|s| gone(&s.path))));
    }

    /// Lets go of what was done to clips of `dir` that are gone from it.
    pub fn sweep(&mut self, dir: &Path, clips: &[Kept]) {
        // An empty folder may be one whose disk is not there.
        if clips.iter().all(|c| c.project) {
            return;
        }
        let there: HashSet<&Path> = clips.iter().map(|c| c.path.as_path()).collect();
        let gone: Vec<PathBuf> = self.edits.keys().filter(|p| p.parent() == Some(dir) && !there.contains(p.as_path())).cloned().collect();
        for path in gone {
            self.edits.remove(&path);
            self.past.remove(&path);
            self.changed.insert(path);
        }
    }

    /// How loud the files of what is at `path` are, where that was not known;
    /// true if it is now.
    pub fn learn(&mut self, path: &Path, loud: impl Fn(&Shot) -> Option<Loud>) -> bool {
        let new = self.edits.get_mut(path).is_some_and(|e| e.learn(loud));
        if new && !self.lacking.contains(path) {
            self.changed.insert(path.into());
        }
        new
    }

    /// Writes down what has changed. `of` says what a clip is.
    pub fn keep(&mut self, of: impl Fn(&Path) -> Option<Source>) {
        for path in std::mem::take(&mut self.changed) {
            let edit = self.edits.get(&path).cloned();
            let (note, folder) = match self.projects.get_mut(&path) {
                Some(base) => {
                    base.saved = wallpaper::unix_now();
                    (Some(Note { clip: base.clip.clone(), own: base.own.clone(), edit: edit.unwrap_or_else(|| Edit::none(&base.own)) }), None)
                }
                // One that was a project has its file by its own name.
                None => (edit.and_then(|edit| Some(Note { own: of(&path)?, clip: path.clone(), edit })), Some(note::CLIPS)),
            };
            let text = note.as_ref().and_then(|n| n.text());
            // Whatever can be done to one is there again.
            #[cfg(test)]
            assert_eq!(text.as_ref().and_then(|t| Note::parse(t)), note);
            let Some(dir) = &self.dir else { continue };
            let is_project = folder.is_none() || path.starts_with(dir);
            let file = match (is_project, path.file_name()) {
                (true, _) => path,
                (false, Some(name)) => dir.join(note::CLIPS).join(format!("{}.json", name.to_string_lossy())),
                _ => continue,
            };
            self.writer.put(file, text);
        }
    }

    /// Nothing is written for a while.
    pub fn rest(&mut self) {
        self.writer.rest();
    }
}

/// Now, as xic writes it behind a clip's name.
fn stamp() -> String {
    let t = crate::tick::now();
    // SAFETY: a struct of numbers, filled in by a call that keeps none of it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, hit, OF};
    use super::*;

    /// A folder with three clips and what is written down about them, gone
    /// with this.
    struct Shelf(PathBuf);

    impl std::ops::Drop for Shelf {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Shelf {
        fn new(name: &str) -> Self {
            let shelf = Shelf(std::env::temp_dir().join(format!("xiq-xlip-{name}-{}", std::process::id())));
            std::fs::create_dir_all(shelf.0.join("Clips")).unwrap();
            for k in 0..3 {
                std::fs::write(shelf.clip(k), b"a clip").unwrap();
            }
            shelf
        }

        fn clip(&self, k: usize) -> PathBuf {
            self.0.join(format!("Clips/Overwatch 2026-12-24 09-05-0{k}.mp4"))
        }

        fn files(&self, of: &str) -> Vec<String> {
            let there = std::fs::read_dir(self.0.join("notes").join(of)).into_iter().flatten().flatten();
            let mut names: Vec<String> = there.map(|e| e.file_name().to_string_lossy().to_string()).collect();
            names.sort();
            names
        }

        /// xlip as it opens after the shell was started, with what it is to
        /// know of the clips.
        fn open(&self) -> AppState {
            let mut app = app(0);
            let works = Works::load(Some(self.0.join("notes")));
            let mut p = Panel::new(0, self.0.join("Clips"), works);
            (p.ready, p.ext) = (true, Tween::new(1.0, 0.1));
            let still = Look::Still(Arc::new(vec![0; (STILL.0 * STILL.1) as usize]));
            for k in 0..3 {
                p.found.insert(self.clip(k), Some((OF, still.clone())));
            }
            p.list(&Default::default());
            app.xlip.panel = Some(p);
            if self.clip(0).exists() {
                self.select(&mut app, &self.clip(0));
            }
            app
        }

        fn select(&self, app: &mut AppState, path: &Path) {
            let at = panel(app).clips.iter().position(|c| c.path == path).unwrap();
            app.select_clip(at);
        }

        /// All of it ends, and is started anew.
        fn again(&self, app: AppState) -> AppState {
            drop(app);
            self.open()
        }
    }

    fn panel(app: &mut AppState) -> &mut Panel {
        app.xlip.panel.as_mut().unwrap()
    }

    fn now(app: &mut AppState) -> Edit {
        let p = panel(app);
        let of = p.source().unwrap();
        p.edit(&of)
    }

    /// The open clip, with the clips `others` after it.
    fn join(app: &mut AppState, others: &[PathBuf]) {
        app.xlip_act(Act::AddClips);
        for path in others {
            let at = panel(app).clips.iter().position(|c| c.path == *path).unwrap();
            app.xlip_press(hit(app, Act::Card(at as u16)), 0.0, 0.0);
            app.xlip_release();
        }
        app.xlip_act(Act::Added);
    }

    fn projects(app: &mut AppState) -> Vec<PathBuf> {
        panel(app).clips.iter().filter(|c| c.project).map(|c| c.path.clone()).collect()
    }

    #[test]
    fn what_was_done_to_a_clip_is_there_after_a_restart_until_it_is_started_over() {
        let shelf = Shelf::new("restart");
        let mut app = shelf.open();
        app.xlip_act(Act::Speed(1));
        app.xlip_act(Act::Height(2));
        let edit = now(&mut app);
        let mut app = shelf.again(app);
        assert_eq!((now(&mut app), shelf.files(note::CLIPS).len()), (edit, 1));
        shelf.select(&mut app, &shelf.clip(1));
        assert!(now(&mut app).is_none(&OF), "another clip is as it was");
        shelf.select(&mut app, &shelf.clip(0));
        app.xlip_act(Act::Reset);
        let mut app = shelf.again(app);
        assert!(now(&mut app).is_none(&OF) && shelf.files(note::CLIPS).is_empty());
    }

    #[test]
    fn nothing_is_written_while_the_button_is_held() {
        let shelf = Shelf::new("held");
        let mut app = shelf.open();
        app.xlip_act(Tab::Edit.act());
        let end = hit(&app, Act::End);
        let (x, y) = (end.track.x as f64, end.area.y as f64 + 3.0);
        app.xlip_press(end, end.area.x as f64 + 3.0, y);
        app.xlip_motion(x + end.track.w as f64 / 2.0, y);
        assert!(now(&mut app).end < 20.0 && !panel(&mut app).works.changed.is_empty());
        app.xlip_release();
        assert!(panel(&mut app).works.changed.is_empty());
        let mut app = shelf.again(app);
        assert!((now(&mut app).end - 15.0).abs() < 0.2);
    }

    #[test]
    fn clips_that_are_joined_are_a_project_and_stay_as_they_were() {
        let shelf = Shelf::new("project");
        let mut app = shelf.open();
        app.xlip_act(Act::Speed(1));
        let alone = now(&mut app);
        join(&mut app, &[shelf.clip(2), shelf.clip(1)]);
        let edit = now(&mut app);
        assert_eq!((edit.shots.len(), projects(&mut app).len()), (3, 1));
        let project = panel(&mut app).path().unwrap().clone();
        assert!(project == projects(&mut app)[0] && view::title(&project).0 == "Overwatch mix" && view::title(&project).1.is_some());
        app.xlip_act(Tab::Clips.act());
        let p = panel(&mut app);
        assert!(p.clips[0].project && p.clips[1..].iter().all(|c| c.used && !c.project));
        // More goes to the same one.
        join(&mut app, &[shelf.clip(1)]);
        assert_eq!((now(&mut app).shots.len(), projects(&mut app)), (4, vec![project.clone()]));
        let edit = now(&mut app);
        let mut app = shelf.again(app);
        assert_eq!(now(&mut app), alone);
        shelf.select(&mut app, &project);
        assert_eq!((now(&mut app), panel(&mut app).works.clips(&project)), (edit, 3));
        // It is no clip to be put into another.
        shelf.select(&mut app, &shelf.clip(1));
        join(&mut app, &[project]);
        assert!(now(&mut app).shots.is_empty() && projects(&mut app).len() == 1);
    }

    #[test]
    fn a_project_of_one_clip_ends_as_it_is_left_and_the_clip_has_what_was_done() {
        let shelf = Shelf::new("single");
        let mut app = shelf.open();
        join(&mut app, &[shelf.clip(1)]);
        app.xlip_key(Key::Undo);
        // It can still be done again.
        assert_eq!((now(&mut app).shots.len(), projects(&mut app).len()), (0, 1));
        app.xlip_key(Key::Redo);
        app.xlip_key(Key::Undo);
        app.xlip_act(Act::Speed(1));
        let edit = now(&mut app);
        shelf.select(&mut app, &shelf.clip(2));
        assert!(projects(&mut app).is_empty() && panel(&mut app).path() == Some(&shelf.clip(2)));
        let mut app = shelf.again(app);
        assert_eq!((now(&mut app), shelf.files(note::PROJECTS).len()), (edit, 0));
    }

    #[test]
    fn a_name_that_is_changed_is_changed_everywhere() {
        let shelf = Shelf::new("names");
        let mut app = shelf.open();
        join(&mut app, &[shelf.clip(1)]);
        let rename = |app: &mut AppState, name: &str| {
            panel(app).naming = Some(name.into());
            app.xlip_key(Key::Enter);
            panel(app).path().unwrap().clone()
        };
        let project = rename(&mut app, "Best of December");
        assert!(view::title(&project).0 == "Best of December" && project.extension().unwrap() == "json");
        shelf.select(&mut app, &shelf.clip(1));
        app.xlip_act(Act::Speed(1));
        let clip = rename(&mut app, "The shot");
        // Another project cannot take the name of the first.
        shelf.select(&mut app, &shelf.clip(2));
        join(&mut app, &[shelf.clip(0)]);
        let other = panel(&mut app).path().unwrap().clone();
        let of = panel(&mut app).works.projects.remove(&other).unwrap();
        let edit = panel(&mut app).works.edits.remove(&other).unwrap();
        let beside = project.with_file_name(project.file_name().unwrap().to_string_lossy().replace("Best of December", "Mine"));
        let p = panel(&mut app);
        p.works.projects.insert(beside.clone(), of);
        p.works.edits.insert(beside.clone(), edit);
        p.lay_out(None);
        shelf.select(&mut app, &beside);
        assert_eq!(rename(&mut app, "Best of December"), beside);
        let mut app = shelf.again(app);
        assert_eq!(panel(&mut app).works.edits[&project].shots[1].path, clip);
        assert_eq!(panel(&mut app).works.edits[&clip].speed, SPEEDS[1]);
        assert_eq!(shelf.files(note::CLIPS), [format!("{}.json", clip.file_name().unwrap().to_string_lossy())]);
    }

    #[test]
    fn a_clip_that_is_deleted_goes_from_its_projects_and_a_project_alone() {
        let shelf = Shelf::new("deleted");
        let mut app = shelf.open();
        join(&mut app, &[shelf.clip(1), shelf.clip(2)]);
        let project = projects(&mut app)[0].clone();
        shelf.select(&mut app, &shelf.clip(1));
        app.xlip_act(Act::Delete);
        assert_eq!(panel(&mut app).ask, Some(Ask::Delete(shelf.clip(1), 1)));
        app.xlip_act(Act::Yes);
        assert!(!shelf.clip(1).exists());
        let mut app = shelf.again(app);
        shelf.select(&mut app, &project);
        assert_eq!(now(&mut app).shots.iter().map(|s| s.path.clone()).collect::<Vec<_>>(), [shelf.clip(0), shelf.clip(2)]);
        app.xlip_act(Act::Delete);
        assert_eq!(panel(&mut app).ask, Some(Ask::Delete(project, 0)));
        app.xlip_act(Act::Yes);
        assert!(projects(&mut app).is_empty() && shelf.clip(0).exists() && shelf.clip(2).exists());
        let mut app = shelf.again(app);
        assert!(projects(&mut app).is_empty() && shelf.files(note::PROJECTS).is_empty());
    }

    #[test]
    fn a_clip_that_is_not_there_for_a_while_is_in_its_project_again() {
        let shelf = Shelf::new("away");
        let mut app = shelf.open();
        join(&mut app, &[shelf.clip(1), shelf.clip(2)]);
        let project = projects(&mut app)[0].clone();
        let edit = now(&mut app);
        let away = shelf.0.join("away.mp4");
        // The first, which it has its size from.
        std::fs::rename(shelf.clip(0), &away).unwrap();
        let mut app = {
            drop(app);
            let mut app = self::app(0);
            let mut p = Panel::new(0, shelf.0.join("Clips"), Works::load(Some(shelf.0.join("notes"))));
            p.list(&Default::default());
            app.xlip.panel = Some(p);
            app
        };
        shelf.select(&mut app, &project);
        assert_eq!((now(&mut app).shots.len(), panel(&mut app).own().unwrap().0), (2, shelf.clip(1)));
        std::fs::rename(&away, shelf.clip(0)).unwrap();
        let mut app = shelf.again(app);
        shelf.select(&mut app, &project);
        assert_eq!(now(&mut app), edit);
    }

    #[test]
    fn a_project_stays_as_written_while_its_clips_are_away_and_others_are_worked_on() {
        for away in [vec![1], vec![0, 1]] {
            let shelf = Shelf::new("others");
            let mut app = shelf.open();
            join(&mut app, &[shelf.clip(1)]);
            let project = projects(&mut app)[0].clone();
            let edit = now(&mut app);
            drop(app);
            let aside = |k: &usize| shelf.0.join(format!("{k}.mp4"));
            for k in &away {
                std::fs::rename(shelf.clip(*k), aside(k)).unwrap();
            }
            let mut app = shelf.open();
            // How loud those are that are left is no change of the user's.
            if away.len() == 1 {
                shelf.select(&mut app, &project);
                panel(&mut app).works.learn(&project, |_| Some([].into()));
                panel(&mut app).keep_works();
            }
            shelf.select(&mut app, &shelf.clip(2));
            app.xlip_act(Act::Speed(1));
            app.show_tab(Tab::Edit);
            app.show_tab(Tab::Clips);
            app.close_xlip();
            drop(app);
            for k in &away {
                std::fs::rename(aside(k), shelf.clip(*k)).unwrap();
            }
            let mut app = shelf.open();
            shelf.select(&mut app, &project);
            assert_eq!(now(&mut app), edit, "{away:?}");
        }
    }

    #[test]
    fn the_rules_let_go_of_no_clip_a_project_needs() {
        let shelf = Shelf::new("rules");
        let mut app = shelf.open();
        join(&mut app, &[shelf.clip(1)]);
        let old = Rules { days: Some(1), gigabytes: None };
        let gone = |works: &Works| {
            let mut all = everything(&shelf.0.join("Clips"), &Default::default(), &works.needed());
            all.iter_mut().for_each(|c| c.saved = 0);
            keep::doomed(&all, old, 1_000_000)
        };
        assert_eq!(gone(&panel(&mut app).works), [shelf.clip(2)]);
        // Nor any at all while nobody can tell which those are.
        drop(app);
        std::fs::write(shelf.0.join("notes/projects/Broken.json"), "{\"form\":1,").unwrap();
        let works = Works::load(Some(shelf.0.join("notes")));
        assert!(gone(&works).is_empty() && works.projects.len() == 1);
        assert_eq!(shelf.files(note::PROJECTS).len(), 2, "it stays where it is");
    }

    #[test]
    fn rejects_what_was_done_to_another_file_of_that_name() {
        let shelf = Shelf::new("replaced");
        let mut app = shelf.open();
        app.xlip_act(Act::Speed(1));
        let mut app = shelf.again(app);
        let other = Source { length: 12.0, ..OF };
        let still = Look::Still(Pixels::default());
        app.on_shown(Done::Clip { path: shelf.clip(0), found: Some((other.clone(), still.clone())) });
        assert!(now(&mut app).is_none(&other));
        // The same file is known again, however often it is looked at.
        let mut app = shelf.again(app);
        for _ in 0..2 {
            app.on_shown(Done::Clip { path: shelf.clip(0), found: Some((OF, still.clone())) });
        }
        assert_eq!(now(&mut app).speed, SPEEDS[1]);
    }

    #[test]
    fn a_project_can_be_deleted_and_renamed_but_has_no_star() {
        let shelf = Shelf::new("card");
        let mut app = shelf.open();
        join(&mut app, &[shelf.clip(1)]);
        app.xlip_act(Tab::Clips.act());
        let has = |app: &AppState, act: Act| drawn(app, 1600).iter().any(|h| h.target == Target::Clip(act));
        assert!(has(&app, Act::Delete) && has(&app, Act::Rename) && has(&app, Act::Copy) && !has(&app, Act::Star));
        app.xlip_act(Act::Star);
        assert!(panel(&mut app).note.contains("kept") && panel(&mut app).clips.iter().all(|c| !c.starred));
        // The copy is called what the project is.
        shelf.select(&mut app, &shelf.clip(1));
        assert!(has(&app, Act::Star));
    }
}
