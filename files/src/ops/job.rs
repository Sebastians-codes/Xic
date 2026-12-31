//! One running op: its questions, its progress and what it has done so far.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::journal::Journal;
use super::{
    Answer, Conflict, Control, Dirs, Event, Kind, Op, Progress, Record, Side, Summary, Unfinished,
};

/// Where in the held answers the one for problems is, past the four pairings.
const PROBLEMS: usize = 4;
const REPORT_EVERY: Duration = Duration::from_millis(100);

pub(super) struct Job<'a> {
    pub dirs: &'a Dirs,
    pub control: &'a Control,
    notify: &'a mut dyn FnMut(Event),
    pub record: Record,
    failed: Vec<(PathBuf, String)>,
    pub progress: Progress,
    reported: Instant,
    reported_bytes: u64,
    /// Taking up a job that was cut off.
    pub resuming: bool,
    /// The note of the copy or move under way.
    pub journal: Option<Journal>,
    /// How often something was found in the way.
    pub asked: u64,
    /// Answers given for all: for each pairing of files and folders, and for problems.
    held: [Option<Answer>; 5],
}

/// Does `op`, blocking until it is over.
pub fn run(op: Op, dirs: &Dirs, control: &Control, mut notify: impl FnMut(Event)) -> Summary {
    let mut job = Job::new(dirs, control, &mut notify);
    job.run(op);
    job.send_progress();
    Summary { record: job.record, failed: job.failed, cancelled: control.is_cancelled() }
}

impl<'a> Job<'a> {
    pub fn new(dirs: &'a Dirs, control: &'a Control, notify: &'a mut dyn FnMut(Event)) -> Self {
        Job {
            dirs,
            control,
            notify,
            record: Record::default(),
            failed: Vec::new(),
            progress: Progress::default(),
            reported: Instant::now(),
            reported_bytes: 0,
            held: [None; 5],
            asked: 0,
            resuming: false,
            journal: None,
        }
    }

    fn run(&mut self, op: Op) {
        match op {
            Op::Copy { sources, into } => self.transfer(&sources, &into, false),
            Op::Move { sources, into } => self.transfer(&sources, &into, true),
            Op::Trash(paths) => self.trash_all(&paths),
            Op::Delete(paths) => self.delete_all(&paths),
            Op::Restore(items) => self.restore_all(&items),
            Op::Purge(items) => self.purge_all(&items),
            Op::Rename(renames) => self.rename_all(&renames),
            Op::Make { path, what } => self.make(&path, &what),
            Op::SetMode { paths, set, clear, recursive } => {
                self.set_mode(&paths, set, clear, recursive)
            }
            Op::SetOwner { paths, user, group, recursive } => {
                self.set_owner(&paths, user, group, recursive)
            }
            Op::Extract { archive, into, only, passphrase } => {
                self.extract(&archive, &into, &only, passphrase.as_deref())
            }
            Op::Compress { sources, archive } => self.compress(&sources, &archive),
            Op::Resume(job) => self.resume(&job),
            Op::Replay(record) => self.replay(record),
        }
    }

    fn resume(&mut self, job: &Unfinished) {
        let Some(journal) = Journal::take(job) else {
            return self.fail(&job.into, "this is being taken up already");
        };
        (self.journal, self.resuming) = (Some(journal), true);
        self.transfer(&job.sources, &job.into, job.moving);
        // kept while there is something left to do
        let left = !self.failed.is_empty() || self.control.is_cancelled();
        if let Some(mut journal) = self.journal.take() {
            journal.keep = left;
        }
    }

    pub fn fail(&mut self, path: &Path, error: impl ToString) {
        self.failed.push((path.to_owned(), error.to_string()));
    }

    /// Runs `what` until it works, or the answer to its failure is to leave it.
    pub fn attempt<T>(
        &mut self,
        path: &Path,
        mut what: impl FnMut(&mut Self) -> io::Result<T>,
    ) -> Option<T> {
        loop {
            if !self.control.go() {
                return None;
            }
            let error = match what(self) {
                Ok(done) => return Some(done),
                Err(_) if self.control.is_cancelled() => return None,
                Err(error) => error.to_string(),
            };
            let answer = self.held[PROBLEMS].unwrap_or_else(|| {
                self.control.clear_answer();
                (self.notify)(Event::Problem { path: path.to_owned(), error: error.clone() });
                let (answer, for_all) = self.control.wait_answer();
                if for_all && answer == Answer::Skip {
                    self.held[PROBLEMS] = Some(answer);
                }
                answer
            });
            match answer {
                Answer::Retry => {}
                Answer::Cancel => return None,
                _ => {
                    self.fail(path, error);
                    return None;
                }
            }
        }
    }

    pub fn ask(&mut self, from: &Path, to: &Path) -> io::Result<Answer> {
        let from = side(from)?;
        let to = side(to)?;
        self.asked += 1;
        let folders = from.kind == Kind::Folder && to.kind == Kind::Folder;
        // "replace all" said of files must not go on to replace whole folders
        let class =
            usize::from(from.kind == Kind::Folder) * 2 + usize::from(to.kind == Kind::Folder);
        if let Some(answer) = self.held[class] {
            return Ok(answer);
        }
        self.control.clear_answer();
        (self.notify)(Event::Conflict(Conflict { from, to, folders }));
        let (answer, for_all) = self.control.wait_answer();
        if for_all {
            self.held[class] = Some(answer);
        }
        Ok(answer)
    }

    /// Notes where the job is, and reports it when it is time.
    pub fn at(&mut self, path: &Path) {
        path.clone_into_path(&mut self.progress.current);
        self.tick();
    }

    pub fn tick(&mut self) {
        if self.reported.elapsed() >= REPORT_EVERY {
            self.send_progress();
        }
    }

    pub fn send_progress(&mut self) {
        self.progress.noted = self.journal.is_some();
        let seconds = self.reported.elapsed().as_secs_f64();
        let bytes = self.progress.bytes_done.saturating_sub(self.reported_bytes);
        if seconds >= REPORT_EVERY.as_secs_f64() {
            let now = (bytes as f64 / seconds) as u64;
            let before = self.progress.speed;
            self.progress.speed = if before == 0 { now } else { (before * 3 + now) / 4 };
            self.reported_bytes = self.progress.bytes_done;
        }
        self.reported = Instant::now();
        (self.notify)(Event::Progress(self.progress.clone()));
    }

    /// Adds what is under `path` to the totals.
    pub fn count(&mut self, path: &Path) {
        if !self.control.go() {
            return;
        }
        let Ok(meta) = fs::symlink_metadata(path) else { return };
        self.progress.items_total += 1;
        if meta.is_file() {
            self.progress.bytes_total += meta.len();
        } else if meta.is_dir() {
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                self.count(&entry.path());
            }
        }
        self.tick();
    }
}

trait CloneIntoPath {
    fn clone_into_path(&self, into: &mut PathBuf);
}

impl CloneIntoPath for Path {
    fn clone_into_path(&self, into: &mut PathBuf) {
        into.clear();
        into.push(self);
    }
}

pub(super) fn kind_of(meta: &fs::Metadata) -> Kind {
    let kind = meta.file_type();
    if kind.is_dir() {
        Kind::Folder
    } else if kind.is_file() {
        Kind::File
    } else if kind.is_symlink() {
        Kind::Link
    } else {
        Kind::Other
    }
}

fn side(path: &Path) -> io::Result<Side> {
    let meta = fs::symlink_metadata(path)?;
    Ok(Side {
        path: path.to_owned(),
        kind: kind_of(&meta),
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}
