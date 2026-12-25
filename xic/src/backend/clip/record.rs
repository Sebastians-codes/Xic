//! `xic record`: what xic shows it is written down as it comes, with the
//! sound beside it, until xic closes its input. xic starts it when the user
//! asks for a recording. The file grows on the disk (`clip::mp4::long`), so
//! that one cut short is not lost, and is written on a thread of its own
//! (`writer`): a write may block for as long as many pictures take.

pub(super) mod writer;

use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use clip::mp4::long::{Fragment, Long, Named};
use clip::mp4::{Sample, Track};
use clip::sound::Frame;

use super::hear::{Hearing, Which};
use super::live::Live;
use super::pace::Pace;
use super::whose::{GAME, Game, MICROPHONE};
use super::{all_told, file, game, hearing, number, pictures, room, tell, which};
use crate::backend::child::Child;
use crate::backend::cpu_time::{local, monotonic};
use crate::backend::poll::PollSet;
use crate::backend::trusted;
use crate::config::CLIP_TRACKS;
use crate::log::Level;
use writer::Writer;

/// How often what there is goes to the disk: this much is lost at worst.
const EACH: Duration = Duration::from_secs(1);
/// Sound is heard of a little after it was: what is younger than this is
/// left for the next time.
const LATE: Duration = Duration::from_millis(250);
/// Sound kept until it is written down.
const KEPT: usize = 10;
/// A picture that stays is written again this often: what plays or cuts the
/// file begins at a picture, and would be off by as long as one is shown.
const BEAT: Duration = Duration::from_millis(100);
/// More than its file counts.
pub(super) const LONGEST: Duration = Duration::from_secs(12 * 3600);

/// What is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The game being played.
    Game,
    /// Some other window.
    Window,
    /// A monitor or a part of one.
    Screen,
}

impl Kind {
    pub const fn word(self) -> &'static str {
        match self {
            Kind::Game => "game",
            Kind::Window => "window",
            Kind::Screen => "screen",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub connector: String,
    pub kind: Kind,
    /// For a whole monitor.
    pub megabits: u32,
    /// Pictures a second.
    pub rate: u32,
    pub sound: Option<Which>,
    pub game: Game,
    pub title: String,
}

impl Wanted {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let [
            connector,
            kind,
            megabits,
            rate,
            sound,
            voice,
            app_id,
            process,
            title,
        ] = args
        else {
            return Err("record takes CONNECTOR KIND MEGABITS RATE SOUND \
                        MICROPHONE APP-ID PROCESS TITLE"
                .to_owned());
        };
        let mut kinds = [Kind::Game, Kind::Window, Kind::Screen].into_iter();
        let kind = kinds.find(|k| k.word() == kind);
        Ok(Wanted {
            connector: connector.clone(),
            kind: kind.ok_or("record: no such kind")?,
            megabits: number(megabits, 200)?,
            rate: pictures(rate)?,
            sound: which(sound, voice)?,
            game: game(app_id, process),
            title: title.clone(),
        })
    }
}

/// What was captured and is not written down yet.
struct Taking {
    pictures: Vec<Sample>,
    bytes: Vec<u8>,
    /// When the last picture was drawn, or written again.
    shown: Option<Duration>,
    /// Up to when sound was written.
    heard: Duration,
    long: Option<Long>,
    writer: Writer,
    /// What a second takes at most, and what the user knows of the disk.
    bits: u64,
    room: room::Told,
    told: Vec<Child>,
}

impl Taking {
    /// Says so when the disk has little room left.
    fn look_at_the_disk(&mut self) {
        // One that cannot be asked is found out as it is written to.
        if let Ok(free) = self.writer.free() {
            self.room.look(free, self.bits, &mut self.told);
        }
    }

    fn picture(&mut self, bytes: &[u8], key: bool, at: Duration) {
        if self.long.is_none() && self.pictures.is_empty() {
            self.heard = at;
        }
        // One drawn before the last was written again is after it all the same.
        let at = self
            .shown
            .map_or(at, |s| at.max(s + Duration::from_micros(100)));
        self.shown = Some(at);
        self.bytes.extend_from_slice(bytes);
        self.pictures.push(Sample {
            length: bytes.len(),
            key,
            at,
        });
    }

    /// Writes what there is at `now`: all pictures but the last, of which
    /// nobody knows yet how long it is shown, or that too at the `end`.
    fn write(
        &mut self,
        live: &Live,
        hearing: Option<&Hearing>,
        now: Duration,
        end: bool,
    ) -> io::Result<()> {
        let done = match end {
            true => self.pictures.len(),
            false => self.pictures.len().saturating_sub(1),
        };
        if self.long.is_none() {
            if self.pictures.is_empty() {
                return Ok(());
            }
            let tracks = if hearing.is_some() { CLIP_TRACKS } else { 0 };
            let rate = hearing.map_or(1, Hearing::rate);
            // Whose each is, is known at the end.
            let names: Vec<_> = (1..=tracks).map(|n| format!("Sound {n}")).collect();
            let names = names.iter().enumerate();
            let sounds: Vec<_> = names
                .map(|(track, name)| Named {
                    track,
                    name,
                    on: true,
                })
                .collect();
            let (long, head) = Long::begin(Some(&track(live)?), &sounds, rate);
            self.writer.add(head, false)?;
            self.long = Some(long);
        }
        let Some(long) = &mut self.long else {
            return Ok(());
        };
        let until = self.pictures.get(done).map_or(now, |p| p.at);
        let length: usize = self.pictures[..done].iter().map(|p| p.length).sum();
        let to = if end { now } else { now.saturating_sub(LATE) };
        let mut first = true;
        loop {
            let sounds = heard(hearing, &mut self.heard, to, long.rate());
            let none = sounds.first().is_none_or(Vec::is_empty);
            if none && !(first && done > 0) {
                break;
            }
            let (pictures, bytes) = match first {
                true => (&self.pictures[..done], &self.bytes[..length]),
                false => (&[][..], &[][..]),
            };
            let part = long.add(&Fragment {
                pictures,
                bytes,
                until,
                sounds: &sounds,
            });
            self.writer.add(part, true)?;
            first = false;
            if none {
                break;
            }
        }
        if !first {
            self.pictures.drain(..done);
            self.bytes.drain(..length);
        }
        Ok(())
    }

    /// Ends the file; whose sound is heard unless others are asked for hangs
    /// on what was recorded.
    fn end(
        mut self,
        live: &Live,
        hearing: Option<&Hearing>,
        now: Duration,
        kind: Kind,
    ) -> io::Result<(PathBuf, Option<io::Error>)> {
        let last = self.write(live, hearing, now, true);
        let Some(mut long) = self.long.take() else {
            self.writer.give_up();
            return Err(io::Error::other("nothing was captured"));
        };
        let (written, failed) = self.writer.wait();
        long.cut(written);
        let names = hearing.map(Hearing::names).unwrap_or_default();
        let named = names.iter().enumerate().map(|(track, name)| Named {
            track,
            name,
            on: match kind {
                Kind::Screen => true,
                Kind::Game | Kind::Window => track == GAME,
            } && (track != MICROPHONE || kind == Kind::Screen),
        });
        let own = kind != Kind::Screen;
        let named: Vec<_> = named
            .filter(|n| long.heard(n.track) || own && n.track == GAME)
            .collect();
        let end = match long.end(Some(&track(live)?), &named) {
            Ok(end) => end,
            Err(refused) => {
                self.writer.give_up();
                return Err(failed.unwrap_or_else(|| io::Error::other(refused)));
            }
        };
        let path = self.writer.finish(&long, &end)?;
        Ok((path, failed.or(last.err())))
    }
}

/// The sound from `from` up to `to`, a second of it at most; `from` is where
/// the rest begins.
fn heard(
    hearing: Option<&Hearing>,
    from: &mut Duration,
    to: Duration,
    rate: u32,
) -> Vec<Vec<Frame>> {
    let Some(hearing) = hearing else {
        return Vec::new();
    };
    let frames = to.saturating_sub(*from).min(EACH).as_nanos() * u128::from(rate) / 1_000_000_000;
    let part = hearing.part(*from, frames as usize, rate);
    *from += Duration::from_nanos((frames * 1_000_000_000 / u128::from(rate.max(1))) as u64);
    part
}

fn track(live: &Live) -> io::Result<Track<'_>> {
    let side = |s: u32| u16::try_from(s).map_err(io::Error::other);
    let (width, height) = live.size();
    Ok(Track {
        width: side(width)?,
        height: side(height)?,
        parameters: live.parameters(),
        refresh: Duration::from_secs(1) / live.rate(),
    })
}

/// Whether xic closed the input.
fn closed(orders: &mut UnixStream) -> io::Result<bool> {
    match orders.read(&mut [0; 16]) {
        Ok(read) => Ok(read == 0),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
        Err(error) => Err(error),
    }
}

/// Runs until xic closes the input or what is recorded is no longer there.
pub fn run(wanted: &Wanted) -> io::Result<()> {
    let mut told = Vec::new();
    let done = record(wanted);
    match &done {
        Ok((path, None)) => {
            crate::log!(Level::Info, "recorded: {}", path.display());
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            tell(&mut told, "Recording saved", &name);
        }
        Ok((path, Some(why))) => {
            crate::log!(Level::Warn, "recorded up to {why}: {}", path.display());
            tell(&mut told, "The recording ended early", &why.to_string());
        }
        Err(error) => tell(&mut told, "Nothing was recorded", &error.to_string()),
    }
    all_told(told);
    done.map(drop)
}

/// Takes down what there is until it is to end; what else ended it.
fn take_down(
    live: &mut Live,
    hearing: Option<&Hearing>,
    taking: &mut Taking,
    orders: &mut UnixStream,
) -> Option<io::Error> {
    let began = monotonic();
    let mut due = began + EACH;
    let mut pace = Pace::new(live.rate(), began);
    let mut polled = PollSet::default();
    let mut turn = || -> io::Result<bool> {
        let now = monotonic();
        if now >= due {
            taking.write(live, hearing, now, false)?;
            taking.look_at_the_disk();
            due = now + EACH;
        }
        if now.saturating_sub(began) > LONGEST {
            return Err(io::Error::other("it is as long as a video can be"));
        }
        let mut wait = due.saturating_sub(now);
        if !live.waiting() {
            match pace.wait(now) {
                Some(next) => wait = wait.min(next),
                None => {
                    live.ask()?;
                    pace.begun(now);
                }
            }
        }
        if let Some(shown) = taking.shown {
            if now >= shown + BEAT {
                let (bytes, key) = live.again()?;
                taking.picture(bytes, key, now);
            }
            let next = taking.shown.unwrap_or(now) + BEAT;
            wait = wait.min(next.saturating_sub(now));
        }
        polled.clear();
        polled.watch(orders.as_fd(), false);
        polled.watch(live.as_fd(), live.unsent());
        polled.wait(Some(wait))?;
        let take = |bytes: &[u8], key, at| taking.picture(bytes, key, at);
        // xic hanging up or the window closing is an end like any other.
        let goes_on = !polled.readable(1) || live.read(Some(take)).unwrap_or(false);
        Ok(goes_on && !(polled.readable(0) && closed(orders)?))
    };
    loop {
        match turn() {
            Ok(true) => {}
            Ok(false) => return None,
            Err(why) => return Some(why),
        }
    }
}

fn record(wanted: &Wanted) -> io::Result<(PathBuf, Option<io::Error>)> {
    let socket = trusted::given()?;
    let mut orders = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    orders.set_nonblocking(true)?;
    let bits = u64::from(wanted.megabits) * 1_000_000;
    let mut live = Live::open(socket, &wanted.connector, true, bits, wanted.rate)?;
    let hearing = hearing(wanted.sound, &wanted.game, &wanted.title, KEPT);
    let hearing = hearing.as_ref();
    let path = file::free(&file::folder()?, &wanted.title, &local(), "mp4")?;
    let mut taking = Taking {
        pictures: Vec::new(),
        bytes: Vec::new(),
        shown: None,
        heard: Duration::ZERO,
        long: None,
        writer: Writer::begin(path)?,
        bits,
        room: room::Told::default(),
        told: Vec::new(),
    };
    taking.look_at_the_disk();
    let why = take_down(&mut live, hearing, &mut taking, &mut orders);
    let told = std::mem::take(&mut taking.told);
    let ended = taking.end(&live, hearing, monotonic(), wanted.kind);
    all_told(told);
    let (path, failed) = ended?;
    Ok((path, failed.or(why)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(index: usize, value: &str) -> Result<Wanted, String> {
        let mut args = [
            "eDP-1", "screen", "60", "120", "all", "off", "", "0", "Screen",
        ];
        args[index] = value;
        Wanted::parse(&args.map(str::to_owned))
    }

    #[test]
    fn accepts_what_xic_asks_for() {
        let kinds = [Kind::Game, Kind::Window, Kind::Screen];
        for kind in kinds {
            assert_eq!(with(1, kind.word()).unwrap().kind, kind);
        }
        assert_eq!(with(3, "120").unwrap().rate, 120);
        assert_eq!(with(7, "77").unwrap().game.process, Some(77));
        assert_eq!(with(4, "off").unwrap().sound, None);
    }

    #[test]
    fn rejects_what_it_cannot_record() {
        assert!(with(1, "sofa").is_err());
        assert!(with(2, "0").is_err());
        assert!(with(3, "61").is_err());
        assert!(with(4, "loud").is_err());
        assert!(Wanted::parse(&[]).is_err());
    }
}
