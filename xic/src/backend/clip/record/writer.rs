//! The thread that puts a recording on the disk. A write may block for
//! hundreds of milliseconds while the file system commits, and pictures come
//! every 16: they are taken on while it does. The file is locked while it
//! grows, which tells it from one whose recorder was killed.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;

use clip::mp4::long::Long;

use super::file::GROWING;

/// Parts that may wait: one is a second long.
const WAITING: usize = 8;
/// Left free on the disk, for the rest of the system and the file's end.
const SPARE: u64 = 1 << 30;

/// Bytes, and whether they are one of the parts a file can end after.
type Part = (Vec<u8>, bool);
/// How many of those are on the disk, and why no more.
type Written = (usize, Option<io::Error>);

pub struct Writer {
    file: File,
    path: PathBuf,
    parts: Option<SyncSender<Part>>,
    thread: Option<JoinHandle<Written>>,
}

/// Bytes free on the disk `file` is on.
#[allow(unsafe_code)]
fn free(file: &File) -> io::Result<u64> {
    // SAFETY: a struct of plain numbers, for which all zeroes is a value.
    let mut told: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: an open descriptor of ours and a struct of the right type, which
    // outlives the call.
    match unsafe { libc::fstatvfs(file.as_raw_fd(), &raw mut told) } {
        0 => Ok(told.f_bavail * told.f_frsize),
        _ => Err(io::Error::last_os_error()),
    }
}

fn room(file: &File) -> io::Result<()> {
    match free(file)? < SPARE {
        true => Err(io::Error::other("the disk is nearly full")),
        false => Ok(()),
    }
}

impl Writer {
    /// A recording that is to be at `path`; there under another name until it
    /// is whole.
    pub fn begin(path: PathBuf) -> io::Result<Self> {
        let growing = path.with_extension(GROWING);
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).open(&growing)?;
        file.try_lock()?;
        if let Err(full) = room(&file) {
            let _ = fs::remove_file(&growing);
            return Err(full);
        }
        let mut out = file.try_clone()?;
        let (parts, taken) = sync_channel::<Part>(WAITING);
        let thread = std::thread::Builder::new().name("xic-record-disk".into());
        let thread = thread.spawn(move || {
            let mut whole = 0;
            while let Ok((bytes, ends)) = taken.recv() {
                if let Err(error) = room(&out).and_then(|()| out.write_all(&bytes)) {
                    return (whole, Some(error));
                }
                whole += usize::from(ends);
            }
            (whole, None)
        })?;
        Ok(Writer {
            file,
            path,
            parts: Some(parts),
            thread: Some(thread),
        })
    }

    /// Hands on what follows in the file. Fails once a write did: [`wait`]
    /// says why.
    ///
    /// [`wait`]: Self::wait
    pub fn add(&self, bytes: Vec<u8>, ends: bool) -> io::Result<()> {
        let sent = self.parts.as_ref().map(|p| p.send((bytes, ends)));
        match sent {
            Some(Ok(())) => Ok(()),
            _ => Err(io::Error::other("the disk takes no more")),
        }
    }

    /// Until all is written, or was not.
    pub fn wait(&mut self) -> Written {
        self.parts = None;
        let done = self.thread.take().map(JoinHandle::join);
        let lost = || (0, Some(io::Error::other("the thread that writes is gone")));
        done.and_then(Result::ok).unwrap_or_else(lost)
    }

    /// Ends the file after what `long` lists with `end`, and gives it its
    /// name. Before the seal is on the disk it is still what it was as it
    /// grew.
    pub fn finish(self, long: &Long, end: &[u8]) -> io::Result<PathBuf> {
        let length = long.length(long.fragments()).unwrap_or(0);
        self.file.set_len(length)?;
        self.file.write_all_at(end, length)?;
        self.file.sync_data()?;
        let (at, seal) = long.seal();
        self.file.write_all_at(&seal, at)?;
        fs::rename(self.path.with_extension(GROWING), &self.path)?;
        Ok(self.path)
    }

    /// There is nothing to keep.
    pub fn give_up(mut self) {
        self.wait();
        let _ = fs::remove_file(self.path.with_extension(GROWING));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use clip::h264::Parameters;
    use clip::mp4::long::Fragment;
    use clip::mp4::{Sample, Track};

    use super::*;
    use crate::scratch::Scratch;

    fn parameters() -> Parameters {
        Parameters {
            sequence: vec![0x67, 100, 0, 51, 1],
            picture: vec![0x68, 1],
        }
    }

    fn track(parameters: &Parameters) -> Track<'_> {
        Track {
            width: 64,
            height: 48,
            parameters,
            refresh: Duration::from_millis(16),
        }
    }

    fn part(long: &mut Long, second: u64) -> Vec<u8> {
        let at = Duration::from_secs(second);
        let picture = Sample {
            length: 7,
            key: true,
            at,
        };
        long.add(&Fragment {
            pictures: &[picture],
            bytes: b"picture",
            until: at + Duration::from_secs(1),
            sounds: &[],
        })
    }

    #[test]
    fn a_recording_has_its_name_only_once_it_is_whole() {
        let dir = Scratch::beside_the_tests("recording");
        let path = dir.join("Screen.mp4");
        let set = parameters();
        let mut writer = Writer::begin(path.clone()).unwrap();
        let (mut long, head) = Long::begin(&track(&set), 0, 1);
        writer.add(head, false).unwrap();
        for second in 0..3 {
            let bytes = part(&mut long, second);
            writer.add(bytes, true).unwrap();
        }
        let growing = path.with_extension(GROWING);
        assert!(!path.exists());
        assert!(File::open(&growing).unwrap().try_lock().is_err(), "in use");
        assert!(matches!(writer.wait(), (3, None)));
        let end = long.end(&track(&set), &[]).unwrap();
        assert_eq!(writer.finish(&long, &end).unwrap(), path);
        let file = fs::read(&path).unwrap();
        assert!(file.ends_with(&end) && !growing.exists());
        assert_eq!(&file[28..32], b"mdat");
    }

    #[test]
    fn nothing_recorded_leaves_nothing() {
        let dir = Scratch::beside_the_tests("recording-none");
        Writer::begin(dir.join("a.mp4")).unwrap().give_up();
        assert_eq!(fs::read_dir(dir.join("")).unwrap().count(), 0);
    }
}
