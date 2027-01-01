//! Writing the record: one at a time, and only ever at the end of a file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{ENDING, EVERY, Frame, KEPT, MAGIC, Names, bytes, files};
use crate::body::Body;
use crate::read::{Reader, Sample};

pub struct Recorder {
    folder: PathBuf,
    /// Held for as long as this one is the one that writes.
    _lock: File,
    /// The file of this hour, which hour that is, and the names in it.
    file: Option<(File, u64, Names)>,
    /// Takes in a sample for each frame, so that a frame is all of the time since the one before.
    body: Body,
    last: Option<Duration>,
}

impl Recorder {
    /// `None` while another pulse writes the record.
    pub fn open(folder: &Path) -> io::Result<Option<Self>> {
        // which programs somebody runs is nobody else's business
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(folder.join("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(fs::TryLockError::Error(why)) => return Err(why),
        }
        let (folder, body) = (folder.to_owned(), Body::exact());
        Ok(Some(Self { folder, _lock: lock, file: None, body, last: None }))
    }

    /// Writes a frame if it is time for the next, and answers it.
    pub fn take(&mut self, sample: &Sample) -> io::Result<Option<Frame>> {
        let first = self.last.is_none();
        // a look comes a little early or late: half of one is no reason to wait for the next
        let early = Duration::from_millis(500);
        if self.last.is_some_and(|last| sample.at.saturating_sub(last) + early < EVERY) {
            return Ok(None);
        }
        self.last = Some(sample.at);
        self.body.take(sample.clone());
        if first {
            return Ok(None);
        }
        let frame = Frame::of(&self.body, sample.wall);
        self.write(&frame)?;
        Ok(Some(frame))
    }

    /// Writes for as long as it runs, and hands each frame to `each`. `reader` is to be one of
    /// its own.
    pub fn run(mut self, mut reader: Reader, mut each: impl FnMut(&Frame)) -> io::Result<()> {
        loop {
            self.take(&reader.read())?.iter().for_each(&mut each);
            std::thread::sleep(EVERY);
        }
    }

    pub fn write(&mut self, frame: &Frame) -> io::Result<()> {
        let hour = (frame.at / 3600.0) as u64;
        if self.file.as_ref().is_none_or(|(_, of, _)| *of != hour) {
            for (began, path) in files(&self.folder) {
                if began < frame.at - KEPT - 3600.0 {
                    fs::remove_file(path)?;
                }
            }
            let name = format!("{:013}.{ENDING}", (frame.at * 1000.0) as u64);
            let path = self.folder.join(name);
            // never one that is there: what a pulse left half written ends it
            let mut file =
                OpenOptions::new().create_new(true).append(true).mode(0o600).open(path)?;
            file.write_all(MAGIC)?;
            self.file = Some((file, hour, Names::default()));
        }
        let Some((file, _, names)) = &mut self.file else { return Ok(()) };
        file.write_all(&bytes::write(frame, names))
    }
}
