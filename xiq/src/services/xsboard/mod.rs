//! The soundboard: sounds of the user's, each with a key that plays it to
//! whoever hears the microphone. What is slow is done here, beside the main
//! loop, which is told.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use super::xlip::song::{self, File};

pub mod play;
pub mod store;
pub mod take;
pub mod who;

/// So often it is looked who hears the microphone, while that is shown.
const LOOK: Duration = Duration::from_secs(2);

/// Something is done.
#[derive(Debug, PartialEq)]
pub enum Done {
    /// The files that a sound can be taken from, newest first.
    Files(Vec<File>),
    /// The sound `id`, to be called so, was taken, or why not.
    Taken { id: u32, name: String, sound: Result<take::Taken, String> },
    /// What the sound `id` looks like.
    Wave { id: u32, bars: Arc<[f32]> },
    /// The programs that hear the microphone now.
    Heard(Vec<String>),
}

#[derive(Clone)]
struct Tell {
    done: Sender<Done>,
    wake: Arc<OwnedFd>,
}

impl Tell {
    fn say(&self, done: Done) -> bool {
        let heard = self.done.send(done).is_ok();
        // SAFETY: one byte into our own pipe; a full one wakes just as well.
        unsafe { libc::write(self.wake.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
        heard
    }
}

/// What works for the soundboard while it is open.
pub struct Worker {
    rx: Receiver<Done>,
    wake: OwnedFd,
    tell: Tell,
    /// The look for who hears the microphone ends with it.
    _open: Sender<()>,
}

impl Worker {
    pub fn spawn() -> Option<Self> {
        let mut fds = [0i32; 2];
        // SAFETY: two numbers for the kernel to fill in.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        // SAFETY: descriptors the kernel just gave us.
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (done, rx) = channel();
        let tell = Tell { done, wake: Arc::new(wake_w) };
        let (open, closed) = channel();
        let telling = tell.clone();
        let look = move || {
            let mut were = None;
            loop {
                let now: Vec<String> = who::look("").map(|g| g.names()).unwrap_or_default();
                if were.as_ref() != Some(&now) && !telling.say(Done::Heard(now.clone())) {
                    return;
                }
                were = Some(now);
                if closed.recv_timeout(LOOK) != Err(RecvTimeoutError::Timeout) {
                    return;
                }
            }
        };
        if !cfg!(test) {
            std::thread::Builder::new().name("xiq-board-who".into()).spawn(look).ok()?;
        }
        Some(Worker { rx, wake, tell, _open: open })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    pub fn done(&self) -> Vec<Done> {
        let mut sink = [0u8; 64];
        // SAFETY: reads into our own memory from our own pipe.
        while unsafe { libc::read(self.wake.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
        self.rx.try_iter().collect()
    }

    fn aside(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let tell = self.tell.clone();
        let _ = std::thread::Builder::new().name("xiq-board".into()).spawn(move || tell.say(work()));
    }

    /// Looks for files with sound in the user's folders.
    pub fn files(&self) {
        self.aside(|| Done::Files(song::list(&take::folders(), &take::kinds())));
    }

    /// Takes the sound out of `of`, as `to`.
    pub fn take(&self, id: u32, name: String, of: take::Of, to: PathBuf) {
        let tell = self.tell.clone();
        let work = move || {
            let sound = take::take(of, &to);
            if !tell.say(Done::Taken { id, name, sound }) {
                // Nobody waits for it any more.
                let _ = std::fs::remove_file(to);
            }
        };
        let _ = std::thread::Builder::new().name("xiq-board".into()).spawn(work);
    }

    /// Finds out what the sounds look like, one after the other.
    pub fn waves(&self, all: Vec<(u32, PathBuf)>) {
        let tell = self.tell.clone();
        let look = move || {
            for (id, path) in all {
                if !tell.say(Done::Wave { id, bars: take::wave(&path) }) {
                    return;
                }
            }
        };
        let _ = std::thread::Builder::new().name("xiq-board".into()).spawn(look);
    }
}

/// The file of the sound `id`.
pub fn file(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("{id}.wav"))
}
