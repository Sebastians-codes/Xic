//! Folders unfolded in the rows of the one they lie in: the rows of all of them as one
//! [`Shown`], each folder's under its own row.
//!
//! Every folder is read, sorted and filtered by a [`Folder`] of its own; here their rows are only
//! laid one after the other, which costs little also where there are a hundred thousand.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::entry::{Entry, GRAFTED, Id, PART};
use super::folder::{Folder, Shown, State};
use super::group::Group;
use super::look::{Filter, Look};

/// Of rows from several folders, which is whose.
#[derive(Default)]
pub(super) struct Branches {
    /// The folder each grafted part is of.
    pub of: Vec<u32>,
    /// Each unfolded folder, and how many it lies in.
    pub folders: Vec<(Arc<Path>, usize)>,
    /// The slots of the unfolded ones.
    pub open: HashSet<u32>,
}

type Names = HashSet<OsString>;

/// What is unfolded below a folder, and the reading of what is in sight of that.
pub struct Unfolded {
    send: Arc<dyn Fn(Shown) + Send + Sync>,
    /// The names that are unfolded, by the folder they lie in. What is unfolded in a folder
    /// stays so while that one is folded, or left.
    open: HashMap<PathBuf, Names>,
    /// Those folded up while there is a filter, which leaves their rows alone: they showed for
    /// what is in them, and would be gone with it.
    folded: HashSet<PathBuf>,
    filter: String,
    root: Option<Shown>,
    root_kept: Names,
    branches: Vec<Branch>,
    /// How many parts were grafted so far. No number is used again, so that no [`Id`] ever
    /// comes to mean another entry.
    given: u32,
    spans: Vec<Span>,
    refused: Option<(PathBuf, Arc<io::Error>)>,
}

/// An unfolded folder in sight.
struct Branch {
    path: Arc<Path>,
    folder: Folder,
    look: Look,
    /// Its own entry, and which reading that is from.
    entry: (Arc<Path>, Id),
    shown: Option<Shown>,
    /// The numbers its parts have among those grafted.
    parts: Vec<u32>,
    /// What its folder was told last.
    kept: Names,
    in_view: Range<usize>,
}

/// Rows of one folder that lie together.
#[derive(Clone, Copy)]
struct Span {
    /// 0 is the root, 1 the first branch.
    of: usize,
    own: usize,
    at: usize,
    len: usize,
}

impl Unfolded {
    /// `send` gets the news of the folders unfolded, on other threads: [`take`](Self::take) is
    /// where they go.
    pub fn new(send: impl Fn(Shown) + Send + Sync + 'static) -> Self {
        Self {
            send: Arc::new(send),
            open: HashMap::new(),
            folded: HashSet::new(),
            filter: String::new(),
            root: None,
            root_kept: Names::new(),
            branches: Vec::new(),
            given: 0,
            spans: Vec::new(),
            refused: None,
        }
    }

    /// Whether there are rows to unfold folders in.
    pub fn is_on(&self) -> bool {
        self.root.is_some()
    }

    /// Reads nothing any more and gives back the rows of `folder` as they are without what was
    /// unfolded, which is remembered.
    pub fn end(&mut self, folder: &Folder) -> Option<Shown> {
        self.branches.clear();
        self.spans.clear();
        self.folded.clear();
        if !std::mem::take(&mut self.root_kept).is_empty() {
            folder.keep(Names::new());
        }
        self.root.take()
    }

    /// The rows of `folder`, which the others are unfolded in.
    pub fn set_root(&mut self, shown: Shown) {
        self.root = Some(shown);
    }

    /// Unfolds a folder or folds it up.
    pub fn set(&mut self, path: &Path, open: bool) {
        let (Some(within), Some(name)) = (path.parent(), path.file_name()) else { return };
        if open || self.filter.is_empty() {
            self.folded.remove(path);
        } else {
            self.folded.insert(path.to_owned());
        }
        if open {
            self.open.entry(within.to_owned()).or_default().insert(name.to_owned());
        } else if let Some(names) = self.open.get_mut(within) {
            names.remove(name);
            if names.is_empty() {
                self.open.remove(within);
            }
        }
    }

    /// The names in the folder at `path` that show whatever the filter says.
    fn kept(&self, path: &Path) -> Names {
        let mut kept = self.open.get(path).cloned().unwrap_or_default();
        let folded = self.folded.iter().filter(|folded| folded.parent() == Some(path));
        kept.extend(folded.filter_map(|folded| folded.file_name().map(OsStr::to_owned)));
        kept
    }

    fn is_open(&self, path: &Path) -> bool {
        let names = path.parent().and_then(|within| self.open.get(within));
        names.zip(path.file_name()).is_some_and(|(names, name)| names.contains(name))
    }

    /// Whether the rows of the folder at `path` are among those that show.
    pub fn shows(&self, path: &Path) -> bool {
        self.branches.iter().any(|branch| *branch.path == *path)
    }

    /// The way down to `below` as far as it shows in the rows of `root`, once those are read.
    pub fn way(&self, root: &Path, below: &Path) -> Option<OsString> {
        let mut names = below.iter();
        let mut way = PathBuf::from(names.next()?);
        for name in names {
            if !self.is_open(&root.join(&way)) {
                break;
            }
            way.push(name);
        }
        Some(way.into_os_string())
    }

    /// Takes in `shown` if it is of a folder unfolded here.
    pub fn take(&mut self, shown: &mut Option<Shown>) -> bool {
        let sent = |branch: &Branch| shown.as_ref().is_some_and(|new| branch.folder.sent(new));
        let Some(at) = self.branches.iter().position(sent) else { return false };
        let Some(shown) = shown.take() else { return false };
        if let State::Failed(error) = &shown.state {
            let path = self.branches[at].path.to_path_buf();
            self.set(&path, false);
            // one that isn't there any more goes with its row
            if !matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) {
                self.refused = Some((path, error.clone()));
            }
            return true;
        }
        let branch = &mut self.branches[at];
        if branch.shown.as_ref().is_some_and(|old| !Arc::ptr_eq(&old.path, &shown.path)) {
            // read anew at another place: until that is done the rows from before stand
            if !shown.settled {
                return false;
            }
            branch.parts.clear();
        }
        branch.shown = Some(shown);
        true
    }

    /// A folder that could not be opened, and was folded up again.
    pub fn refused(&mut self) -> Option<(PathBuf, Arc<io::Error>)> {
        self.refused.take()
    }

    pub fn set_look(&mut self, look: &Look) {
        if self.filter != look.filter {
            self.filter.clone_from(&look.filter);
            self.folded.clear();
        }
        let look = Look { group: Group::None, ..look.clone() };
        for branch in &mut self.branches {
            branch.set_look(&look);
        }
    }

    pub fn refresh(&self) {
        self.branches.iter().for_each(|branch| branch.folder.refresh());
    }

    /// The rows on the screen, for `folder` and those unfolded in it.
    pub fn in_view(&mut self, folder: &Folder, rows: Range<usize>) {
        let mut seen: Vec<Option<Range<usize>>> = vec![None; self.branches.len() + 1];
        for span in &self.spans {
            let (from, to) = (rows.start.max(span.at), rows.end.min(span.at + span.len));
            if from < to {
                let own = from - span.at + span.own..to - span.at + span.own;
                let all = seen[span.of].get_or_insert(own.clone());
                *all = all.start.min(own.start)..all.end.max(own.end);
            }
        }
        let mut seen = seen.into_iter().map(Option::unwrap_or_default);
        folder.in_view(seen.next().unwrap_or_default());
        for (branch, rows) in self.branches.iter_mut().zip(seen) {
            if branch.in_view != rows {
                branch.in_view = rows.clone();
                branch.folder.in_view(rows);
            }
        }
    }

    /// All rows as they are now. `folder` is the one that the others are unfolded in, `look` how
    /// it is looked at.
    pub fn shown(&mut self, folder: &Folder, look: &Look) -> Option<Shown> {
        self.follow();
        let root = self.root.clone()?;
        self.spans.clear();
        self.set_look(look);
        let look = Look { group: Group::None, ..look.clone() };
        let mut growth = Growth {
            filter: Filter::new(&root.look.filter),
            old: std::mem::take(&mut self.branches),
            unfolded: self,
            look,
            rows: Vec::new(),
            sections: Vec::new(),
            branches: Branches::default(),
            left_out: 0,
            settled: root.settled,
        };
        match growth.unfolded.open.contains_key(&*root.path) {
            true => growth.add(0, &root.path, &root, 0),
            // the rows of a hundred thousand stand as they are where none of them is unfolded
            false => {
                let all = Span { of: 0, own: 0, at: 0, len: root.rows.len() };
                growth.unfolded.spans.push(all);
            }
        }
        let Growth { rows, sections, mut branches, left_out, settled, .. } = growth;

        let kept = self.kept(&root.path);
        if self.root_kept != kept {
            folder.keep(kept.clone());
            self.root_kept = kept;
        }
        let mut all = root;
        if !self.branches.is_empty() {
            (all.rows, all.sections) = (rows.into(), sections.into());
        }
        branches.of = vec![0; self.given as usize];
        all.entries.grow(self.given);
        for (number, branch) in self.branches.iter().enumerate() {
            let Some(shown) = &branch.shown else { continue };
            for (own, &part) in branch.parts.iter().enumerate() {
                branches.of[part as usize] = number as u32;
                all.entries.graft(part, &shown.entries, own);
            }
            all.folders += shown.folders;
            all.files += shown.files;
            all.bytes += shown.bytes;
            all.hidden += shown.hidden;
            all.filtered += shown.filtered;
            all.live &= shown.live;
        }
        all.folders -= left_out;
        all.filtered += left_out;
        all.settled = settled;
        let reads = |shown: &Shown| matches!(shown.state, State::Reading);
        let known = |branch: &Branch| branch.shown.as_ref().is_some_and(|shown| !reads(shown));
        if matches!(all.state, State::Ready) && !self.branches.iter().all(known) {
            all.state = State::Reading;
        }
        all.branches = Some(Arc::new(branches));
        Some(all)
    }

    /// What was given another name stays unfolded under that.
    fn follow(&mut self) {
        let renamed = |branch: &Branch| {
            let within = branch.path.parent()?;
            let root = self.root.as_ref().filter(|root| *root.path == *within);
            let found = || self.branches.iter().find(|other| *other.path == *within);
            let shown = root.or_else(|| found()?.shown.as_ref())?;
            let (reading, id) = &branch.entry;
            let slot = shown.entries.slot(*id).filter(|_| Arc::ptr_eq(reading, &shown.path))?;
            let name = OsStr::from_bytes(shown.entries.name(slot));
            let other = branch.path.file_name() != Some(name);
            other.then(|| (branch.path.to_path_buf(), within.join(name)))
        };
        let renamed: Vec<_> = self.branches.iter().filter_map(renamed).collect();
        for (from, to) in renamed {
            self.moved(&from, &to);
        }
    }

    fn moved(&mut self, from: &Path, to: &Path) {
        self.set(from, false);
        self.set(to, true);
        let there = |path: &Path| {
            let below = path.strip_prefix(from).ok()?;
            Some(if below.as_os_str().is_empty() { to.to_owned() } else { to.join(below) })
        };
        let under: Vec<_> = self.open.keys().filter_map(|k| Some((k.clone(), there(k)?))).collect();
        for (old, new) in under {
            let names = self.open.remove(&old).unwrap_or_default();
            self.open.entry(new).or_default().extend(names);
        }
        for branch in &mut self.branches {
            let Some(path) = there(&branch.path) else { continue };
            branch.path = path.as_path().into();
            branch.folder = open(&self.send, path, &branch.look);
            (branch.kept, branch.in_view) = (Names::new(), 0..0);
        }
    }
}

fn open(send: &Arc<dyn Fn(Shown) + Send + Sync>, path: PathBuf, look: &Look) -> Folder {
    let send = send.clone();
    Folder::open(path, look.clone(), move |shown| send(shown))
}

impl Branch {
    fn set_look(&mut self, look: &Look) {
        if self.look != *look {
            self.look = look.clone();
            self.folder.set_look(look.clone());
        }
    }
}

/// The rows of all while they are laid together.
struct Growth<'a> {
    unfolded: &'a mut Unfolded,
    /// Those that showed before, until they are found again.
    old: Vec<Branch>,
    look: Look,
    filter: Filter,
    rows: Vec<u32>,
    sections: Vec<(u32, u32)>,
    branches: Branches,
    /// Folders the filter takes away after all.
    left_out: usize,
    settled: bool,
}

impl Growth<'_> {
    /// Adds the rows `shown` of the folder at `path`, number `of`, which lies `depth` deep.
    fn add(&mut self, of: usize, path: &Path, shown: &Shown, depth: usize) {
        let parts = match of {
            0 => None,
            _ => Some(self.unfolded.branches[of - 1].parts.clone()),
        };
        let slot = |own: u32| match &parts {
            None => own,
            Some(parts) => GRAFTED + parts[own as usize / PART] * PART as u32 + own % PART as u32,
        };
        let names = self.unfolded.open.get(path).cloned();
        self.rows.reserve(shown.rows.len());
        let mut sections = shown.sections.iter().peekable();
        let mut section = None;
        for (row, &own) in shown.rows.iter().enumerate() {
            if let Some(&(_, number)) = sections.next_if(|&&(at, _)| at as usize == row) {
                section = Some(number);
            }
            let at = self.rows.len();
            self.rows.push(slot(own));
            self.span(of, row, at);
            if let Some(names) = &names
                && let entry = shown.entries.get(own)
                && entry.is_folder()
                && names.contains(entry.name)
            {
                self.unfold(path, (shown, &entry), slot(own), depth + 1);
                // it was kept only for what might be in it
                if self.rows.len() == at + 1 && !self.filter.matches(entry.name) {
                    self.rows.pop();
                    self.unspan();
                    self.left_out += 1;
                    continue;
                }
            }
            if let Some(number) = section.take() {
                self.sections.push((at as u32, number));
            }
        }
    }

    fn unfold(
        &mut self,
        within: &Path,
        (shown, entry): (&Shown, &Entry<'_>),
        slot: u32,
        depth: usize,
    ) {
        let path = within.join(entry.name);
        let known = self.old.iter().position(|branch| *branch.path == *path);
        let mut branch = match known {
            Some(known) => self.old.swap_remove(known),
            None => Branch {
                path: path.as_path().into(),
                folder: open(&self.unfolded.send, path.clone(), &self.look),
                look: self.look.clone(),
                entry: (shown.path.clone(), entry.id),
                shown: None,
                parts: Vec::new(),
                kept: Names::new(),
                in_view: 0..0,
            },
        };
        branch.entry = (shown.path.clone(), entry.id);
        branch.set_look(&self.look);
        let kept = self.unfolded.kept(&path);
        if branch.kept != kept {
            branch.folder.keep(kept.clone());
            branch.kept = kept;
        }
        let rows = branch.shown.clone();
        let parts = rows.as_ref().map_or(0, |rows| rows.entries.parts());
        while branch.parts.len() < parts {
            branch.parts.push(self.unfolded.given);
            self.unfolded.given += 1;
        }
        self.settled &= rows.as_ref().is_some_and(|r| r.settled && r.look == self.look);
        self.branches.open.insert(slot);
        self.branches.folders.push((branch.path.clone(), depth));
        self.unfolded.branches.push(branch);
        if let Some(rows) = rows {
            self.add(self.unfolded.branches.len(), &path, &rows, depth);
        }
    }

    fn span(&mut self, of: usize, own: usize, at: usize) {
        match self.unfolded.spans.last_mut() {
            Some(last) if last.of == of && last.own + last.len == own => last.len += 1,
            _ => self.unfolded.spans.push(Span { of, own, at, len: 1 }),
        }
    }

    /// Takes the last row back.
    fn unspan(&mut self) {
        let Some(last) = self.unfolded.spans.last_mut() else { return };
        last.len -= 1;
        if last.len == 0 {
            self.unfolded.spans.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    use super::super::place;
    use super::*;

    /// A folder with others unfolded in it, as a tab has it.
    struct Tree {
        root: PathBuf,
        folder: Folder,
        unfolded: Unfolded,
        look: Look,
        news: Receiver<Shown>,
        shown: Option<Shown>,
    }

    impl Tree {
        /// With these files, each in the folders its name says.
        fn new(name: &str, files: &[&str]) -> Tree {
            let root = place(name);
            for file in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "four").unwrap();
            }
            let (send, news) = channel();
            let sender = send.clone();
            let look = Look::default();
            let folder = Folder::open(&root, look.clone(), move |shown| _ = send.send(shown));
            let unfolded = Unfolded::new(move |shown| _ = sender.send(shown));
            Tree { root, folder, unfolded, look, news, shown: None }
        }

        fn set(&mut self, path: &str, open: bool) {
            self.unfolded.set(&self.root.join(path), open);
            self.shown = self.unfolded.shown(&self.folder, &self.look);
        }

        fn filter(&mut self, filter: &str) {
            self.look.filter = filter.to_owned();
            self.folder.set_look(self.look.clone());
            self.unfolded.set_look(&self.look);
        }

        /// The rows, each with a dot for every folder it is unfolded in.
        fn said(&self) -> String {
            let Some(shown) = &self.shown else { return String::new() };
            let said = |entry: Entry<'_>| {
                let open = if shown.unfolded(&entry) == Some(true) { "/" } else { "" };
                format!("{}{}{open}", ".".repeat(shown.depth_of(&entry)), entry.name.display())
            };
            shown.iter().map(said).collect::<Vec<_>>().join(" ")
        }

        /// Takes the news in until the rows are `said`.
        #[track_caller]
        fn until(&mut self, said: &str) -> Shown {
            loop {
                if let Some(shown) = &self.shown
                    && shown.settled
                    && matches!(shown.state, State::Ready)
                    && shown.look == self.look
                    && self.said() == said
                {
                    return shown.clone();
                }
                let Ok(new) = self.news.recv_timeout(Duration::from_secs(10)) else {
                    panic!("{said} never came: {}", self.said());
                };
                if self.folder.sent(&new) {
                    self.unfolded.set_root(new);
                } else {
                    self.unfolded.take(&mut Some(new));
                }
                self.shown = self.unfolded.shown(&self.folder, &self.look);
            }
        }
    }

    fn row(shown: &Shown, name: &str) -> usize {
        shown.row_named(name.as_ref()).unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn a_folder_unfolds_under_its_row_and_folds_up_again() {
        let mut tree = Tree::new("unfolds", &["a/b/deep", "a/one", "c/two", "top"]);
        let before = tree.until("a c top");
        let ids: Vec<Id> = before.iter().map(|entry| entry.id).collect();
        tree.set("a", true);
        let shown = tree.until("a/ .b .one c top");
        assert_eq!((shown.folders, shown.files, shown.bytes), (3, 2, 8));
        // those that were there are the same still
        let still = ids.iter().map(|&id| shown.row_of(id).unwrap()).collect::<Vec<_>>();
        assert_eq!(still, [0, 3, 4]);
        tree.set("a/b", true);
        let shown = tree.until("a/ .b/ ..deep .one c top");
        let deep = shown.get(row(&shown, "a/b/deep")).unwrap();
        assert_eq!(shown.path_of(&deep), tree.root.join("a/b/deep"));
        assert_eq!(shown.folder_of(&deep), tree.root.join("a/b"));
        assert_eq!(
            (shown.row_above(2), shown.row_above(3), shown.row_above(4)),
            (Some(1), Some(0), None)
        );
        assert_eq!(shown.own_rows(0..shown.len()), 3);
        let gone = deep.id;
        // what was unfolded in it is so again
        tree.set("a", false);
        assert_eq!(tree.until("a c top").row_of(gone), None);
        tree.set("a", true);
        assert_eq!(tree.until("a/ .b/ ..deep .one c top").row_of(gone), None);
        // and the rows without all that are still at hand
        assert_eq!(tree.unfolded.end(&tree.folder).unwrap().len(), 3);
        assert!(!tree.unfolded.is_on());
    }

    #[test]
    fn a_name_is_looked_for_in_its_own_folder() {
        let mut tree = Tree::new("named", &["a/same", "b/same", "same"]);
        tree.until("a b same");
        tree.set("a", true);
        tree.set("b", true);
        let shown = tree.until("a/ .same b/ .same same");
        assert_eq!([row(&shown, "a/same"), row(&shown, "b/same"), row(&shown, "same")], [1, 3, 4]);
        assert_eq!(shown.row_named("c/same".as_ref()), None);
        let way = |below: &str| tree.unfolded.way(&tree.root, below.as_ref()).unwrap();
        assert_eq!(
            (way("a/same"), way("a/x/y"), way("c/x")),
            ("a/same".into(), "a/x".into(), "c".into())
        );
    }

    #[test]
    fn what_changes_in_an_unfolded_folder_shows() {
        let mut tree = Tree::new("changes", &["a/one", "a/b/deep", "top"]);
        tree.until("a top");
        tree.set("a", true);
        tree.set("a/b", true);
        let one = tree.until("a/ .b/ ..deep .one top");
        let one = one.get(3).unwrap().id;
        fs::write(tree.root.join("a/new"), "").unwrap();
        assert_eq!(tree.until("a/ .b/ ..deep .new .one top").row_of(one), Some(4));
        fs::remove_dir_all(tree.root.join("a/b")).unwrap();
        tree.until("a/ .new .one top");
        fs::remove_dir_all(tree.root.join("a")).unwrap();
        tree.until("top");
        assert!(tree.unfolded.refused().is_none());
    }

    #[test]
    fn a_folder_given_another_name_stays_unfolded() {
        let mut tree = Tree::new("renamed", &["a/b/deep", "a/one", "top"]);
        tree.until("a top");
        tree.set("a", true);
        tree.set("a/b", true);
        tree.until("a/ .b/ ..deep .one top");
        fs::rename(tree.root.join("a"), tree.root.join("z")).unwrap();
        let shown = tree.until("z/ .b/ ..deep .one top");
        let deep = shown.get(2).unwrap();
        assert_eq!(shown.path_of(&deep), tree.root.join("z/b/deep"));
        // and is read where it is now
        fs::write(tree.root.join("z/b/more"), "").unwrap();
        tree.until("z/ .b/ ..deep ..more .one top");
    }

    #[test]
    fn a_filter_finds_what_is_unfolded_and_leaves_the_way_to_it() {
        let mut tree = Tree::new("filter", &["a/b/fit", "a/one", "c/two", "fit"]);
        tree.until("a c fit");
        for path in ["a", "a/b", "c"] {
            tree.set(path, true);
        }
        tree.until("a/ .b/ ..fit .one c/ .two fit");
        tree.filter("fit");
        let shown = tree.until("a/ .b/ ..fit fit");
        assert_eq!((shown.folders, shown.files, shown.filtered), (2, 2, 3));
        // one that is folded up has its row still, to be unfolded again
        tree.set("a/b", false);
        tree.until("a/ .b fit");
        tree.set("a/b", true);
        tree.until("a/ .b/ ..fit fit");
        tree.filter("two");
        tree.until("c/ .two");
        tree.filter("");
        tree.until("a/ .b/ ..fit .one c/ .two fit");
        // without the unfolded ones it leaves out what it would anywhere
        tree.filter("fit");
        tree.until("a/ .b/ ..fit fit");
        tree.unfolded.end(&tree.folder);
        loop {
            let new = tree.news.recv_timeout(Duration::from_secs(10)).unwrap();
            if tree.folder.sent(&new) && new.len() == 1 {
                break;
            }
        }
    }

    #[test]
    fn a_folder_that_cannot_be_read_folds_up_and_says_why() {
        use std::os::unix::fs::PermissionsExt;
        let mut tree = Tree::new("refused", &["a/one", "top"]);
        let mode =
            |mode| fs::set_permissions(tree.root.join("a"), fs::Permissions::from_mode(mode));
        mode(0).unwrap();
        if fs::read_dir(tree.root.join("a")).is_ok() {
            return; // nothing is closed to root
        }
        tree.until("a top");
        tree.set("a", true);
        tree.until("a top");
        let (path, error) = tree.unfolded.refused().unwrap();
        fs::set_permissions(tree.root.join("a"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((path, error.kind()), (tree.root.join("a"), io::ErrorKind::PermissionDenied));
    }

    #[test]
    fn groups_begin_at_the_rows_they_began_at() {
        let mut tree = Tree::new("groups", &["a/one", "bee", "cat"]);
        tree.until("a bee cat");
        tree.look.group = Group::Letter;
        tree.folder.set_look(tree.look.clone());
        tree.set("a", true);
        let shown = tree.until("a/ .one bee cat");
        let rows: Vec<usize> = shown.sections().map(|(row, _)| row).collect();
        assert_eq!(rows, [0, 2, 3]);
    }
}
