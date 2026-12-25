//! `xic sound`: sound alone, that of all programs, each on a track of its own,
//! and the user's voice if they want that. Either its last seconds are kept
//! for as long as xic runs it, and saved when told to, in a game or not; or it
//! is written down until xic closes the input. It captures nothing of the
//! screen.

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clip::mp4::long::Long;
use clip::sound::{Frame, silent};

use super::apart::{self, KIND, RATE};
use super::hear::{Hearing, Which};
use super::record::LONGEST;
use super::record::writer::Writer;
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
/// What a second takes with two programs heard at once: each, and both
/// together.
const BITS: u64 = 3 * RATE as u64 * size_of::<Frame>() as u64 * 8;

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

/// Listens to all there is, `anew` as [`Which`] says.
fn listen(microphone: bool, seconds: usize, anew: bool) -> io::Result<Hearing> {
    let which = Which {
        all: true,
        microphone,
        anew,
    };
    Hearing::begin(connect()?, Game::default(), None, which, seconds)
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
            match listen(self.microphone, self.seconds, true) {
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
        let heard = hearing.part(end.saturating_sub(length), frames, RATE);
        save(folder, date, &heard, &hearing.names())
    }
}

/// Saves what was `heard` on each track, whose `names` are, from the first of
/// it on.
fn save(folder: &Path, date: &Date, heard: &[Vec<Frame>], names: &[String]) -> io::Result<PathBuf> {
    let first = |t: &Vec<Frame>| t.iter().position(|f| !silent(std::slice::from_ref(f)));
    let Some(first) = heard.iter().filter_map(first).min() else {
        let seconds = heard.first().map_or(0, Vec::len) / RATE as usize;
        let why = format!("Nothing was to be heard in the last {seconds} seconds");
        return Err(io::Error::other(why));
    };
    let path = file::free(folder, TITLE, date, KIND)?;
    file::whole(path, |mut file| {
        let (mut long, head) = apart::begin();
        file.write_all(&head)?;
        let length = heard.iter().map(Vec::len).min().unwrap_or(0);
        for from in (first..length).step_by(RATE as usize) {
            let to = length.min(from + RATE as usize);
            let second = heard.iter().map(|t| t[from..to].to_vec());
            file.write_all(&apart::add(&mut long, second.collect()))?;
        }
        file.write_all(&apart::end(&long, names)?)?;
        let (at, seal) = long.seal();
        file.write_all_at(&seal, at)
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
    long: Long,
    writer: Writer,
    /// Up to when it goes.
    from: Duration,
}

impl Growing {
    fn begin(path: PathBuf, from: Duration) -> io::Result<Self> {
        let writer = Writer::begin(path)?;
        let (long, head) = apart::begin();
        writer.add(head, false)?;
        Ok(Growing { long, writer, from })
    }

    /// Writes what `part` gives from the last of it up to `to`, a second at a
    /// time: of so many frames from a moment on.
    fn write(
        &mut self,
        to: Duration,
        part: impl Fn(Duration, usize) -> Vec<Vec<Frame>>,
    ) -> io::Result<()> {
        let second = 1_000_000_000;
        loop {
            let left = to.saturating_sub(self.from).as_nanos() * u128::from(RATE) / second;
            let frames = left.min(u128::from(RATE));
            if frames == 0 {
                return Ok(());
            }
            let bytes = apart::add(&mut self.long, part(self.from, frames as usize));
            self.writer.add(bytes, true)?;
            self.from += Duration::from_nanos((frames * second / u128::from(RATE)) as u64);
        }
    }

    /// Its path, unless there is nothing on it, and what kept some of it from
    /// being written.
    fn end(mut self, names: &[String]) -> io::Result<(PathBuf, Option<io::Error>)> {
        let (written, failed) = self.writer.wait();
        self.long.cut(written);
        match apart::end(&self.long, names) {
            Ok(end) => Ok((self.writer.finish(&self.long, &end)?, failed)),
            Err(error) => {
                self.writer.give_up();
                Err(failed.unwrap_or(error))
            }
        }
    }
}

/// Writes down all that is heard until xic closes the input; what else ended
/// it.
fn record(
    orders: &mut UnixStream,
    microphone: bool,
    told: &mut Vec<Child>,
) -> io::Result<(PathBuf, Option<io::Error>)> {
    let hearing = listen(microphone, BEHIND, false)?;
    let path = file::free(&file::sounds()?, TITLE, &local(), KIND)?;
    let began = monotonic();
    let mut growing = Growing::begin(path, began)?;
    let mut room = room::Told::default();
    let part = |from, frames| hearing.part(from, frames, RATE);
    let mut polled = PollSet::default();
    let mut turn = |growing: &mut Growing| -> io::Result<bool> {
        room.look(growing.writer.free()?, BITS, told);
        polled.clear();
        polled.watch(orders.as_fd(), false);
        polled.watch(hearing.ending().unwrap_or(orders.as_fd()), false);
        polled.wait(Some(EACH))?;
        if polled.readable(0) && matches!(order(orders)?, Order::End) {
            return Ok(false);
        }
        growing.write(monotonic().saturating_sub(LATE), part)?;
        if hearing.over() {
            return Err(io::Error::other("the sound server is gone"));
        }
        match monotonic().saturating_sub(began) > LONGEST {
            true => Err(io::Error::other("it is as long as a sound file can be")),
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
    let (path, failed) = growing.end(&hearing.names())?;
    Ok((path, failed.or(why).or(last.err())))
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

    fn names() -> Vec<String> {
        ["Spotify", "Microphone", "Discord"]
            .map(str::to_owned)
            .into()
    }

    /// How often each of those on the left alone is in the file at `path`.
    fn count<const N: usize>(path: &Path, samples: [i16; N]) -> [usize; N] {
        let file = std::fs::read(path).unwrap();
        samples.map(|s| {
            let frame = [s.to_le_bytes(), [0; 2]].concat();
            file.windows(4).filter(|w| *w == frame).count()
        })
    }

    #[test]
    fn what_was_heard_is_saved_from_the_first_of_it_on() {
        let dir = Scratch::beside_the_tests("sound-saved");
        let folder = dir.join("Recordings");
        let second = RATE as usize;
        let of = |from: usize, level| {
            let mut track = vec![[0; 2]; second * 3];
            track[from..from + 100].fill([level, 0]);
            track
        };
        let heard = [of(second, 0x7a7a), of(0, 0), of(second * 2, 0x7b7b)];
        let path = save(&folder, &DATE, &heard, &names()).unwrap();
        assert!(path.ends_with("Sound 2026-12-25 20-05-07.m4a"));
        // Heard one after the other: all together is the same bytes.
        assert_eq!(count(&path, [0x7a7a, 0x7b7b]), [100, 100]);
        // The second in which nobody was heard is not there, and those with
        // them are there once.
        let length = std::fs::metadata(&path).unwrap().len() as usize;
        assert!((3 * 4 * second..3 * 4 * second + 8000).contains(&length));
        // Another in the same second is beside it.
        assert_ne!(save(&folder, &DATE, &heard, &names()).unwrap(), path);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn nothing_heard_is_not_saved_and_the_user_hears_why() {
        let dir = Scratch::beside_the_tests("sound-none");
        let silence = [vec![[1; 2]; RATE as usize * 30]];
        let error = save(&dir.join("x"), &DATE, &silence, &names()).unwrap_err();
        assert!(error.to_string().contains("last 30 seconds"), "{error}");
        assert!(!dir.join("x").exists());
    }

    #[test]
    fn a_recording_goes_on_from_where_it_was_a_second_at_a_time() {
        let dir = Scratch::beside_the_tests("sound-growing");
        let path = dir.join("Sound.m4a");
        let start = Duration::from_secs(100);
        let mut growing = Growing::begin(path.clone(), start).unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        for tenth in [1, 3, 3, 24] {
            let part = |at: Duration, count| {
                asked.borrow_mut().push(((at - start).as_millis(), count));
                vec![vec![[0x7a7a, 0]; count], vec![[0; 2]; count]]
            };
            growing
                .write(start + Duration::from_millis(tenth * 100), part)
                .unwrap();
        }
        let of = [
            (0, 4_800),
            (100, 9_600),
            (300, 48_000),
            (1_300, 48_000),
            (2_300, 4_800),
        ];
        assert_eq!(*asked.borrow(), of);
        assert!(!path.exists(), "not under its name while it grows");
        let (made, failed) = growing.end(&names()).unwrap();
        assert!(made == path && failed.is_none());
        assert_eq!(count(&path, [0x7a7a]), [115_200]);
        assert_eq!(std::fs::read_dir(dir.join("")).unwrap().count(), 1);
    }

    #[test]
    fn a_silent_recording_leaves_nothing() {
        let dir = Scratch::beside_the_tests("sound-silent");
        let mut growing = Growing::begin(dir.join("Sound.m4a"), Duration::ZERO).unwrap();
        let silence = |_, count| vec![vec![[0; 2]; count]];
        growing.write(Duration::from_millis(10), silence).unwrap();
        assert!(
            growing
                .end(&names())
                .unwrap_err()
                .to_string()
                .contains("Nothing")
        );
        assert_eq!(std::fs::read_dir(dir.join("")).unwrap().count(), 0);
    }
}
