//! What was done, and doing the reverse of it.
//!
//! Replaying a step leaves the step that reverses that, so undo and redo are the same work.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, lchown};
use std::path::{Path, PathBuf};

use super::job::Job;
use super::{New, Op, Trashed};

/// Steps kept for undo and for redo.
const KEPT: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Moved or renamed.
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    /// A copy, or an item back from the trash.
    Created(PathBuf),
    Trashed(Trashed),
    /// Made empty, to be removed again if it still is.
    Made {
        path: PathBuf,
        what: New,
        mode: u32,
    },
    Unmade {
        path: PathBuf,
        what: New,
        mode: u32,
    },
    Mode {
        path: PathBuf,
        before: u32,
        after: u32,
    },
    Owner {
        path: PathBuf,
        before: (u32, u32),
        after: (u32, u32),
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Way {
    #[default]
    Do,
    Undo,
    Redo,
}

/// What one job did.
#[derive(Clone, Debug, Default)]
pub struct Record {
    verb: &'static str,
    count: usize,
    way: Way,
    steps: Vec<Step>,
    /// Of a replay that was cancelled: the steps it did not get to.
    left: Vec<Step>,
}

impl Record {
    /// What to call it: "copy of 3 items".
    pub fn name(&self) -> String {
        let items = if self.count == 1 { "item" } else { "items" };
        format!("{} of {} {items}", self.verb, self.count)
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub(super) fn label(&mut self, verb: &'static str, count: usize) {
        (self.verb, self.count) = (verb, count);
    }

    pub(super) fn push(&mut self, step: Step) {
        self.steps.push(step);
    }

    pub(super) fn len(&self) -> usize {
        self.steps.len()
    }

    pub(super) fn truncate(&mut self, length: usize) {
        self.steps.truncate(length);
    }

    /// What came out of the trash is new where it is: the moves since `mark` out of `trashed`.
    pub(super) fn moved_become_created(&mut self, mark: usize, trashed: &Path) {
        for step in self.steps.split_off(mark) {
            match step {
                Step::Moved { from, to } if from.starts_with(trashed) => {
                    self.steps.push(Step::Created(to));
                }
                Step::Unmade { path, .. } if path.starts_with(trashed) => {}
                step => self.steps.push(step),
            }
        }
    }

    fn with(&self, steps: Vec<Step>) -> Record {
        Record { steps, way: Way::Do, left: Vec::new(), ..*self }
    }
}

/// What can be undone and redone.
#[derive(Default)]
pub struct History {
    undo: Vec<Record>,
    redo: Vec<Record>,
}

impl History {
    /// Takes in what a job did, an undo or redo too.
    pub fn add(&mut self, record: Record) {
        let left = (!record.left.is_empty()).then(|| record.with(record.left.clone()));
        let done = (!record.steps.is_empty()).then(|| record.with(record.steps.clone()));
        let (back, forth) = match record.way {
            Way::Do => {
                if done.is_some() {
                    self.redo.clear();
                }
                (None, done)
            }
            Way::Undo => {
                self.redo.extend(done);
                (None, left)
            }
            Way::Redo => (left, done),
        };
        self.redo.extend(back);
        self.undo.extend(forth);
        for stack in [&mut self.undo, &mut self.redo] {
            let over = stack.len().saturating_sub(KEPT);
            stack.drain(..over);
        }
    }

    /// The job that undoes the last one, taken off the history until it is added again.
    pub fn undo(&mut self) -> Option<Op> {
        self.undo.pop().map(|record| Op::Replay(Record { way: Way::Undo, ..record }))
    }

    pub fn redo(&mut self) -> Option<Op> {
        self.redo.pop().map(|record| Op::Replay(Record { way: Way::Redo, ..record }))
    }

    /// What [`History::undo`] would undo.
    pub fn undo_name(&self) -> Option<String> {
        self.undo.last().map(Record::name)
    }

    pub fn redo_name(&self) -> Option<String> {
        self.redo.last().map(Record::name)
    }
}

impl Job<'_> {
    /// Reverses the steps, the last first.
    pub(super) fn replay(&mut self, of: super::Record) {
        self.record.label(of.verb, of.count);
        self.record.way = of.way;
        self.progress.items_total += of.steps.len() as u64;
        let mut steps = of.steps;
        let mut undone = Vec::new();
        while let Some(step) = steps.pop() {
            if !self.control.go() {
                steps.push(step);
                break;
            }
            let done = self.progress.items_done;
            // cancelled, skipped or half done: it can be tried again
            if !self.reverse(&step) {
                undone.push(step);
            }
            self.progress.items_done = done + 1;
        }
        steps.extend(undone.into_iter().rev());
        self.record.left = steps;
    }

    /// Whether nothing of the step is left to do.
    fn reverse(&mut self, step: &Step) -> bool {
        let gone = |path: &Path| {
            fs::symlink_metadata(path)
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
        };
        match step {
            Step::Moved { from, to } => {
                // nothing to bring back: say so once and let it go
                if gone(to) {
                    self.fail(to, "no longer there");
                    return true;
                }
                let back = super::copy::parent_of(from);
                self.attempt(back, |_| fs::create_dir_all(back)).is_some()
                    && self.move_item(to, from)
            }
            Step::Created(path) => {
                gone(path) || self.attempt(path, |job| job.trash_one(path)).is_some()
            }
            Step::Trashed(item) => {
                if gone(&item.file) {
                    self.fail(&item.original, "no longer in the trash");
                    return true;
                }
                self.restore(item)
            }
            Step::Made { path, what, mode } => self.unmake(path, what, *mode),
            Step::Unmade { path, what, mode } => {
                self.attempt(path, |job| job.make_one(path, what, Some(*mode))).is_some()
            }
            Step::Mode { path, before, after } => {
                if gone(path) {
                    self.fail(path, "no longer there");
                    return true;
                }
                let changed = self.attempt(path, |_| {
                    fs::set_permissions(path, fs::Permissions::from_mode(*before))
                });
                if changed.is_some() {
                    let path = path.clone();
                    self.record.push(Step::Mode { path, before: *after, after: *before });
                }
                changed.is_some()
            }
            Step::Owner { path, before, after } => {
                if gone(path) {
                    self.fail(path, "no longer there");
                    return true;
                }
                let changed = self.attempt(path, |_| lchown(path, Some(before.0), Some(before.1)));
                if changed.is_some() {
                    let path = path.clone();
                    self.record.push(Step::Owner { path, before: *after, after: *before });
                }
                changed.is_some()
            }
        }
    }

    /// Removes what was made, or trashes it if it holds something by now.
    fn unmake(&mut self, path: &Path, what: &New, mode: u32) -> bool {
        let Ok(meta) = fs::symlink_metadata(path) else { return true };
        let done = self.attempt(path, |job| {
            let removed = match what {
                New::File if meta.is_file() && meta.len() == 0 => fs::remove_file(path),
                New::Link(_) if meta.is_symlink() => fs::remove_file(path),
                New::Folder if meta.is_dir() => fs::remove_dir(path),
                _ => Err(std::io::ErrorKind::DirectoryNotEmpty.into()),
            };
            match removed {
                Ok(()) => {
                    let mode = if meta.is_symlink() { mode } else { meta.mode() };
                    let (path, what) = (path.to_owned(), what.clone());
                    job.record.push(Step::Unmade { path, what, mode });
                    Ok(())
                }
                Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
                    job.trash_one(path)
                }
                Err(error) => Err(error),
            }
        });
        done.is_some()
    }
}
