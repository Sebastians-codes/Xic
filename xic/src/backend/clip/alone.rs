//! `xic sound`: sound alone, that of all programs together and the user's
//! voice if they want that. Either its last seconds are kept for as long as
//! xic runs it, and saved when told to, in a game or not; or it is written
//! down until xic closes the input. It captures nothing of the screen.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clip::sound::{Frame, mix, silent};
use clip::wav;

use super::hear::{Hearing, Which};
use super::whose::Game;
use super::{Order, SAVE, all_told, file, number, order, room, tell};
use crate::backend::child::Child;
use crate::backend::cpu_time::{Date, local, monotonic};
use crate::backend::pipewire::connect;
use crate::backend::poll::PollSet;
use crate::backend::trusted;
use crate::log::Level;

/// What its files are called.
const TITLE: &str = "Sound";
/// Samples a second of every file, whatever the sound server's.
const RATE: u32 = 48_000;
/// Sound is heard of a little after it was: what is saved waits this long.
const LATE: Duration = Duration::from_millis(250);
/// More than is saved is kept, for that.
const SPARE: usize = 2;
/// The sound server may come later than xic, or anew.
const AGAIN: Duration = Duration::from_secs(5);
/// How often a recording goes to the disk.
const EACH: Duration = Duration::from_secs(1);
/// Seconds of sound a recording may be behind with.
const BEHIND: usize = 10;
const BITS: u64 = RATE as u64 * wav::FRAME * 8;

/// What is asked of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    /// The last so many seconds are kept.
    Keep {
        seconds: u32,
        microphone: bool,
    },
    Record {
        microphone: bool,
    },
}

impl Wanted {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let voice = |word: &str| match word {
            "on" => Ok(true),
            "off" => Ok(false),
            _ => Err(format!("{word:?} is not on or off")),
        };
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args[..] {
            ["keep", seconds, microphone] => Ok(Wanted::Keep {
                seconds: number(seconds, 600)?,
                microphone: voice(microphone)?,
            }),
            ["record", microphone] => Ok(Wanted::Record {
                microphone: voice(microphone)?,
            }),
            _ => Err("sound takes keep SECONDS MICROPHONE, or record MICROPHONE".to_owned()),
        }
    }
}

pub fn run(wanted: Wanted) -> io::Result<()> {
    // Nothing is asked over it: that it closes tells xic that this ended.
    let _connection = trusted::given()?;
    let mut orders = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    orders.set_nonblocking(true)?;
    match wanted {
        Wanted::Keep {
            seconds,
            microphone,
        } => keep(&mut orders, seconds, microphone),
        Wanted::Record { microphone } => {
            let mut told = Vec::new();
            let done = record(&mut orders, microphone, &mut told);
            match &done {
                Ok((path, None)) => tell(&mut told, "Sound recorded", &named(path)),
                Ok((_, Some(why))) => {
                    tell(&mut told, "The recording ended early", &why.to_string());
                }
                Err(error) => tell(&mut told, "Nothing was recorded", &error.to_string()),
            }
            all_told(told);
            done.map(|(path, _)| crate::log!(Level::Info, "recorded: {}", path.display()))
        }
    }
}

fn named(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn listen(microphone: bool, seconds: usize) -> io::Result<Hearing> {
    let which = Which {
        all: true,
        microphone,
        apart: false,
    };
    Hearing::begin(connect()?, Game::default(), TITLE, which, seconds)
}

/// What is heard, begun anew when the sound server is.
struct Listening {
    microphone: bool,
    seconds: usize,
    hearing: Option<Hearing>,
    /// When to try next.
    next: Duration,
    /// That there is none was written down.
    noted: bool,
}

impl Listening {
    /// Sees to it that something listens; when to look again if nothing does.
    fn follow(&mut self, now: Duration) -> Option<Duration> {
        if self.hearing.as_ref().is_some_and(Hearing::over) {
            self.hearing = None;
            self.next = now + AGAIN;
        }
        if self.hearing.is_none() && now >= self.next {
            match listen(self.microphone, self.seconds) {
                Ok(hearing) => (self.hearing, self.noted) = (Some(hearing), false),
                Err(error) => {
                    self.next = now + AGAIN;
                    if !std::mem::replace(&mut self.noted, true) {
                        crate::log!(Level::Warn, "no sound is kept yet: {error}");
                    }
                }
            }
        }
        self.hearing.is_none().then_some(self.next)
    }

    /// Saves the `length` up to `end`.
    fn save(
        &self,
        length: Duration,
        end: Duration,
        folder: &Path,
        date: &Date,
    ) -> io::Result<PathBuf> {
        let none = || io::Error::other("There is no sound server to hear anything from");
        let hearing = self.hearing.as_ref().ok_or_else(none)?;
        let frames = (length.as_secs() * u64::from(RATE)) as usize;
        let heard = mix(&hearing.part(end.saturating_sub(length), frames, RATE));
        save(folder, date, &heard)
    }
}

/// Saves what was `heard`, from the first of it on.
fn save(folder: &Path, date: &Date, heard: &[Frame]) -> io::Result<PathBuf> {
    let first = heard.iter().position(|f| !silent(std::slice::from_ref(f)));
    let Some(first) = first else {
        let seconds = heard.len() / RATE as usize;
        let why = format!("Nothing was to be heard in the last {seconds} seconds");
        return Err(io::Error::other(why));
    };
    let heard = &heard[first..];
    let path = file::free(folder, TITLE, date, "wav")?;
    file::whole(path, |mut file| {
        file.write_all(&wav::head(RATE, heard.len() as u64))?;
        file.write_all(&wav::bytes(heard))
    })
}

fn keep(orders: &mut UnixStream, seconds: u32, microphone: bool) -> io::Result<()> {
    crate::log!(Level::Info, "keeping the last {seconds} s of all sound");
    let mut listening = Listening {
        microphone,
        seconds: seconds as usize + SPARE,
        hearing: None,
        next: Duration::ZERO,
        noted: false,
    };
    // When the key was pressed, for what is yet to be saved.
    let mut asked: Option<Duration> = None;
    let (mut told, mut room) = (Vec::new(), room::Told::default());
    let mut polled = PollSet::default();
    loop {
        let now = monotonic();
        let again = listening.follow(now);
        if let Some(end) = asked.filter(|&at| now >= at + LATE) {
            asked = None;
            let length = Duration::from_secs(seconds.into());
            let folder = file::sounds();
            let saved = folder.and_then(|to| listening.save(length, end, &to, &local()));
            say(&saved, &mut room, &mut told);
        }
        let next = [again, asked.map(|at| at + LATE)];
        let wait = next.into_iter().flatten().min();
        polled.clear();
        polled.watch(orders.as_fd(), false);
        if let Some(ending) = listening.hearing.as_ref().and_then(Hearing::ending) {
            polled.watch(ending, false);
        }
        polled.wait(wait.map(|at| at.saturating_sub(now)))?;
        if polled.readable(0) {
            match order(orders)? {
                Order::End => return Ok(()),
                Order::Is(SAVE) => asked = asked.or(Some(monotonic())),
                Order::Is(_) | Order::None => {}
            }
        }
    }
}

/// Tells the user what became of it.
fn say(saved: &io::Result<PathBuf>, room: &mut room::Told, told: &mut Vec<Child>) {
    match saved {
        Ok(path) => {
            crate::log!(Level::Info, "sound saved: {}", path.display());
            tell(told, "Sound saved", &named(path));
            if let Ok(free) = File::open(path).and_then(|file| room::free(&file)) {
                room.look(free, BITS, told);
            }
        }
        Err(error) => {
            crate::log!(Level::Info, "no sound is saved: {error}");
            tell(told, "No sound saved", &error.to_string());
        }
    }
}

/// A recording as it grows.
struct Growing {
    file: File,
    path: PathBuf,
    frames: u64,
    /// Up to when it goes.
    from: Duration,
    /// There was something to be heard.
    heard: bool,
}

impl Growing {
    fn begin(path: PathBuf, from: Duration) -> io::Result<Self> {
        let growing = Growing {
            file: File::create_new(&path)?,
            path,
            frames: 0,
            from,
            heard: false,
        };
        room::there_is(room::free(&growing.file)?).inspect_err(|_| growing.remove())?;
        Ok(growing)
    }

    fn remove(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    /// Writes what `part` gives from the last of it up to `to`: of so many
    /// frames from a moment on.
    fn write(
        &mut self,
        to: Duration,
        part: impl FnOnce(Duration, usize) -> Vec<Vec<Frame>>,
    ) -> io::Result<()> {
        let second = 1_000_000_000;
        let frames = to.saturating_sub(self.from).as_nanos() * u128::from(RATE) / second;
        let frames = (frames as u64).min(wav::MOST - self.frames);
        if frames == 0 && self.frames == wav::MOST {
            return Err(io::Error::other("it is as long as a sound file can be"));
        }
        let heard = mix(&part(self.from, frames as usize));
        self.heard |= !silent(&heard);
        let at = wav::HEAD as u64 + self.frames * wav::FRAME;
        self.file.write_all_at(&wav::bytes(&heard), at)?;
        self.frames += frames;
        self.file.write_all_at(&wav::head(RATE, self.frames), 0)?;
        self.from += Duration::from_nanos((u128::from(frames) * second / u128::from(RATE)) as u64);
        Ok(())
    }

    /// Its path, unless there is nothing on it.
    fn end(self) -> io::Result<PathBuf> {
        if !self.heard {
            self.remove();
            return Err(io::Error::other("Nothing was to be heard"));
        }
        self.file.sync_data()?;
        Ok(self.path)
    }
}

/// Writes down all that is heard until xic closes the input; what else ended
/// it.
fn record(
    orders: &mut UnixStream,
    microphone: bool,
    told: &mut Vec<Child>,
) -> io::Result<(PathBuf, Option<io::Error>)> {
    let hearing = listen(microphone, BEHIND)?;
    let path = file::free(&file::sounds()?, TITLE, &local(), "wav")?;
    let mut growing = Growing::begin(path, monotonic())?;
    let mut room = room::Told::default();
    let part = |from, frames| hearing.part(from, frames, RATE);
    let mut polled = PollSet::default();
    let mut turn = |growing: &mut Growing| -> io::Result<bool> {
        let free = room::free(&growing.file)?;
        room.look(free, BITS, told);
        room::there_is(free)?;
        polled.clear();
        polled.watch(orders.as_fd(), false);
        polled.watch(hearing.ending().unwrap_or(orders.as_fd()), false);
        polled.wait(Some(EACH))?;
        if polled.readable(0) && matches!(order(orders)?, Order::End) {
            return Ok(false);
        }
        growing.write(monotonic().saturating_sub(LATE), part)?;
        match hearing.over() {
            true => Err(io::Error::other("the sound server is gone")),
            false => Ok(true),
        }
    };
    let why = loop {
        match turn(&mut growing) {
            Ok(true) => {}
            Ok(false) => break None,
            Err(why) => break Some(why),
        }
    };
    // The last of it is yet to be heard of.
    let end = monotonic();
    polled.clear();
    polled.wait(Some(LATE))?;
    let last = growing.write(end, part);
    Ok((growing.end()?, why.or(last.err())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const DATE: Date = Date {
        year: 2026,
        month: 12,
        day: 25,
        hour: 20,
        minute: 5,
        second: 7,
    };

    fn parse(args: &[&str]) -> Result<Wanted, String> {
        let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
        Wanted::parse(&args)
    }

    #[test]
    fn accepts_what_xic_asks_for() {
        let keep = Wanted::Keep {
            seconds: 30,
            microphone: false,
        };
        assert_eq!(parse(&["keep", "30", "off"]), Ok(keep));
        let record = Wanted::Record { microphone: true };
        assert_eq!(parse(&["record", "on"]), Ok(record));
    }

    #[test]
    fn rejects_no_time_no_word_and_too_little_said() {
        for args in [
            &["keep", "0", "off"][..],
            &["keep", "30", "maybe"],
            &["keep", "30"],
            &["record"],
            &["hum", "on"],
            &[],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn what_was_heard_is_saved_from_the_first_of_it_on() {
        let dir = Scratch::beside_the_tests("sound-saved");
        let folder = dir.join("Recordings");
        let mut heard = vec![[0; 2]; 10];
        heard.extend([[500, -500], [0, 0], [7, 7]]);
        let path = save(&folder, &DATE, &heard).unwrap();
        assert!(path.ends_with("Sound 2026-12-25 20-05-07.wav"));
        let file = std::fs::read(&path).unwrap();
        assert_eq!(file[..wav::HEAD], wav::head(RATE, 3));
        assert_eq!(file[wav::HEAD..], wav::bytes(&heard[10..]));
        // Another in the same second is beside it.
        assert_ne!(save(&folder, &DATE, &heard).unwrap(), path);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn nothing_heard_is_not_saved_and_the_user_hears_why() {
        let dir = Scratch::beside_the_tests("sound-none");
        let silence = vec![[1; 2]; RATE as usize * 30];
        let error = save(&dir.join("x"), &DATE, &silence).unwrap_err();
        assert!(error.to_string().contains("last 30 seconds"), "{error}");
        assert!(!dir.join("x").exists());
    }

    #[test]
    fn a_recording_is_a_whole_file_at_every_moment() {
        let dir = Scratch::beside_the_tests("sound-growing");
        let path = dir.join("Sound.wav");
        let start = Duration::from_secs(100);
        let mut growing = Growing::begin(path.clone(), start).unwrap();
        let mut from = Vec::new();
        for (tenth, frames) in [(1, 4_800), (3, 14_400), (3, 14_400), (4, 19_200)] {
            let to = start + Duration::from_millis(tenth * 100);
            let part = |at, count| {
                from.push(at);
                vec![vec![[300, 300]; count], vec![[1, 2]; count]]
            };
            growing.write(to, part).unwrap();
            let file = std::fs::read(&path).unwrap();
            assert_eq!(file[..wav::HEAD], wav::head(RATE, frames));
            assert_eq!(file.len() as u64, wav::HEAD as u64 + frames * wav::FRAME);
            assert_eq!(file[wav::HEAD..][..4], wav::bytes(&[[301, 302]]));
        }
        assert_eq!(from[1], start + Duration::from_millis(100));
        assert_eq!(growing.end().unwrap(), path);
    }

    #[test]
    fn a_silent_recording_leaves_nothing_and_one_too_long_ends() {
        let dir = Scratch::beside_the_tests("sound-silent");
        let path = dir.join("Sound.wav");
        let mut growing = Growing::begin(path.clone(), Duration::ZERO).unwrap();
        let silence = |_, count| vec![vec![[0; 2]; count]];
        growing.write(Duration::from_millis(10), silence).unwrap();
        growing.frames = wav::MOST;
        assert!(growing.write(Duration::from_secs(1), silence).is_err());
        assert!(growing.end().is_err() && !path.exists());
    }
}
