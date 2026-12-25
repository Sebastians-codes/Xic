//! The programs' sound, taken in on a thread of its own: a turn missed is a
//! gap in it, and encoding a picture may take longer than one. The pictures'
//! side only reads what was kept. Sound that cannot be had is no reason to
//! have no clips.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use clip::sound::Sound;

use super::whose::{self, GAME, Game, MICROPHONE, Tracks};
use crate::backend::pipewire::Ears;
use crate::backend::poll::PollSet;
use crate::backend::priority;
use crate::config::CLIP_TRACKS;
use crate::log::Level;

/// Until the graph says its own.
const USUAL_RATE: u32 = 48_000;

/// What is to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Which {
    /// Every program, each on its track; else only the game.
    pub all: bool,
    pub microphone: bool,
    /// Each on a track of its own; else all are the first, and there is one
    /// more for the microphone.
    pub apart: bool,
}

impl Which {
    fn tracks(self) -> usize {
        match self.apart {
            true => CLIP_TRACKS,
            false => MICROPHONE + 1,
        }
    }
}

struct Kept {
    sound: Sound,
    tracks: Tracks,
}

pub struct Hearing {
    kept: Arc<Mutex<Kept>>,
    /// The thread ends when this does.
    end: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
}

fn lock(kept: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Listener {
    ears: Ears,
    game: Game,
    which: Which,
    seconds: usize,
    kept: Arc<Mutex<Kept>>,
}

impl Listener {
    fn run(&mut self, end: OwnedFd) -> io::Result<()> {
        let mut polled = PollSet::default();
        loop {
            polled.clear();
            polled.watch(end.as_fd(), false);
            self.ears.watch(&mut polled);
            polled.wait(None)?;
            if polled.readable(0) {
                return Ok(());
            }
            self.turn()?;
            let (game, which, kept) = (&self.game, self.which, &self.kept);
            self.ears.hear(|playing| {
                let line = playing.process.map(whose::line).unwrap_or_default();
                let track = match game.is(&line) {
                    true => GAME,
                    false if which.all && !which.apart => GAME,
                    false if which.all => lock(kept).tracks.of(&whose::name(playing)),
                    false => return None,
                };
                Some(track as u32)
            })?;
        }
    }

    fn turn(&mut self) -> io::Result<()> {
        let Some((clock, sides)) = self.ears.turn()? else {
            return Ok(());
        };
        let mut kept = lock(&self.kept);
        if kept.sound.rate() != clock.rate {
            kept.sound = Sound::new(self.which.tracks(), self.seconds, clock.rate);
        }
        kept.sound.push(clock.at, clock.frames, sides);
        Ok(())
    }
}

impl Hearing {
    /// Listens to what `server` has played until dropped, keeping the last `seconds`.
    pub fn begin(
        server: UnixStream,
        game: Game,
        title: &str,
        which: Which,
        seconds: usize,
    ) -> io::Result<Self> {
        let microphone = which.microphone.then_some(MICROPHONE as u32);
        let ears = Ears::new(server, "xic-clip", which.tracks() as u32, microphone)?;
        let kept = Arc::new(Mutex::new(Kept {
            sound: Sound::new(which.tracks(), seconds, USUAL_RATE),
            tracks: Tracks::new(title),
        }));
        let mut listener = Listener {
            ears,
            game,
            which,
            seconds,
            kept: Arc::clone(&kept),
        };
        let (ours, theirs) = UnixStream::pair()?;
        let thread = std::thread::Builder::new().name("xic-clip-sound".into());
        let thread = thread.spawn(move || {
            if let Err(error) = priority::raise() {
                crate::log!(Level::Debug, "the sound's thread stays as it is: {error}");
            }
            if let Err(error) = listener.run(theirs.into()) {
                crate::log!(Level::Warn, "no more sound is heard: {error}");
            }
        })?;
        Ok(Hearing {
            kept,
            end: Some(ours),
            thread: Some(thread),
        })
    }

    /// Whether nothing more will be heard: the sound server is gone.
    pub fn over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Readable once it is [`over`](Self::over), or about to be.
    pub fn ending(&self) -> Option<BorrowedFd<'_>> {
        self.end.as_ref().map(AsFd::as_fd)
    }

    /// What comes from now on is not of what was kept last.
    pub fn restart(&self) {
        lock(&self.kept).sound.clear();
    }

    /// How many samples there are a second.
    pub fn rate(&self) -> u32 {
        lock(&self.kept).sound.rate()
    }

    pub fn names(&self) -> Vec<String> {
        lock(&self.kept).tracks.names().to_vec()
    }

    /// `frames` of each track there can be from `from` on, `rate` a second
    /// whatever the graph's is now.
    pub fn part(&self, from: Duration, frames: usize, rate: u32) -> Vec<Vec<clip::sound::Frame>> {
        let tracks = 0..lock(&self.kept).sound.tracks();
        let one = |track| {
            let kept = lock(&self.kept);
            let own = kept.sound.rate();
            if own == rate {
                return kept.sound.cut(track, from, frames);
            }
            let scaled = |n: usize| (n as u64 * u64::from(own) / u64::from(rate.max(1))) as usize;
            let cut = kept.sound.cut(track, from, scaled(frames) + 1);
            (0..frames).map(|n| cut[scaled(n)]).collect()
        };
        tracks.map(one).collect()
    }

    /// Each track something is to be heard on, from `from` on for `length`:
    /// its name and its samples. The game's is there even if silent, so that
    /// it always comes first. And how many samples there are a second.
    pub fn cut(&self, from: Duration, length: Duration) -> (u32, Vec<Heard>) {
        let (rate, names) = {
            let kept = lock(&self.kept);
            (kept.sound.rate(), kept.tracks.names().to_vec())
        };
        let frames = (length.as_nanos() * u128::from(rate) / 1_000_000_000) as usize;
        let tracks = names.into_iter().enumerate();
        let tracks = tracks.map(|(index, name)| Heard {
            // One at a time: the thread waits no longer than that.
            frames: lock(&self.kept).sound.cut(index, from, frames),
            name,
        });
        let heard = tracks.enumerate();
        let heard = heard.filter(|(i, h)| *i == GAME || !clip::sound::silent(&h.frames));
        (rate, heard.map(|(_, h)| h).collect())
    }
}

/// A track of a clip.
pub struct Heard {
    pub name: String,
    pub frames: Vec<clip::sound::Frame>,
}

impl Drop for Hearing {
    fn drop(&mut self) {
        self.end = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(all(test, feature = "hw"))]
mod tests;
