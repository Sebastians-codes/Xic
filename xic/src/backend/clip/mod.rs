//! `xic clip`: the program xic starts beside a game to keep its last seconds
//! (`live`), told by single bytes on its input when to save them (`file`) and
//! when the game is not to be seen. It is a process of its own so that
//! encoding never holds up a frame, and ends when xic closes its input. The
//! same with all written down as it comes, for as long as the user wants, is
//! `xic record` (`record`).

mod file;
mod hear;
mod live;
mod pace;
pub mod record;
mod whose;

use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::child::Child;
use super::cpu_time::{local, monotonic};
use super::pipewire::connect;
use super::poll::PollSet;
use super::trusted;
use crate::config::{CLIP_RATES, CLIP_TELLER};
use crate::log::Level;
use clip::ring::Ring;
use file::Clip;
use hear::{Hearing, Which};
use live::Live;
use pace::Pace;
use whose::Game;

/// More than a clip is long, for the group it begins in and for seconds that
/// take more than their share.
const SPARE: usize = 3;

/// How long the last message to the user has to be given.
const TELLING: Duration = Duration::from_secs(2);

/// What the program is told.
pub const SAVE: u8 = b's';
pub const PAUSE: u8 = b'p';
pub const RESUME: u8 = b'r';

/// What to keep, as xic asks for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The monitor the game is on.
    pub connector: String,
    pub seconds: u32,
    pub megabits: u32,
    /// Pictures a second.
    pub rate: u32,
    /// None for pictures alone.
    pub sound: Option<Which>,
    pub game: Game,
    /// The game's.
    pub title: String,
}

impl Wanted {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let [
            connector,
            seconds,
            megabits,
            rate,
            sound,
            voice,
            app_id,
            process,
            title,
        ] = args
        else {
            return Err("clip takes CONNECTOR SECONDS MEGABITS RATE SOUND \
                        MICROPHONE APP-ID PROCESS TITLE"
                .to_owned());
        };
        Ok(Wanted {
            connector: connector.clone(),
            seconds: number(seconds, 600)?,
            megabits: number(megabits, 200)?,
            rate: pictures(rate)?,
            sound: which(sound, voice)?,
            game: game(app_id, process),
            title: title.clone(),
        })
    }
}

fn which(sound: &str, voice: &str) -> Result<Option<Which>, String> {
    let microphone = voice == "on";
    let all = match sound {
        "off" => return Ok(None),
        "game" => false,
        "all" => true,
        _ => return Err(format!("{sound:?} is not all, game or off")),
    };
    Ok(Some(Which { all, microphone }))
}

fn game(app_id: &str, process: &str) -> Game {
    Game {
        app_id: app_id.to_owned(),
        process: process.parse().ok().filter(|&p| p > 1),
    }
}

fn number(text: &str, most: u32) -> Result<u32, String> {
    let number = text.parse().ok().filter(|n| (1..=most).contains(n));
    number.ok_or_else(|| format!("{text:?} is not 1 to {most}"))
}

fn pictures(rate: &str) -> Result<u32, String> {
    let rate = number(rate, u32::MAX)?;
    let known = CLIP_RATES.contains(&rate).then_some(rate);
    known.ok_or_else(|| format!("no clip has {rate} pictures a second"))
}

/// Tells the user, and has the notifier collected later.
fn tell(told: &mut Vec<Child>, title: &str, body: &str) {
    told.retain_mut(|child| !child.has_ended());
    let [program, arguments @ ..] = CLIP_TELLER else {
        return;
    };
    let mut command = Command::new(program);
    command.args(arguments).args([title, body]);
    command.env_remove(trusted::SOCKET_VARIABLE);
    command.stdin(Stdio::null()).stdout(Stdio::null());
    match Child::spawn(command) {
        Ok(child) => told.push(child),
        Err(error) => crate::log!(Level::Info, "{program}: {error}"),
    }
}

/// Lets the last of what the user is `told` be said before this process ends:
/// a notifier still running then would be ended with it.
fn all_told(told: Vec<Child>) {
    let until = monotonic() + TELLING;
    let mut polled = PollSet::default();
    for mut child in told {
        while !child.has_ended() && monotonic() < until {
            polled.clear();
            polled.watch(child.as_fd(), false);
            let left = until.saturating_sub(monotonic());
            if polled.wait(Some(left)).is_err() {
                return;
            }
        }
    }
}

/// Clips go on without sound where there is none to be had.
fn hearing(which: Option<Which>, game: &Game, title: &str, seconds: usize) -> Option<Hearing> {
    let which = which?;
    connect()
        .and_then(|server| Hearing::begin(server, game.clone(), title, which, seconds))
        .inspect_err(|error| crate::log!(Level::Warn, "clips have no sound: {error}"))
        .ok()
}

/// Room for `seconds` of `bits` and `rate` pictures each.
fn ring(bits: u64, rate: u32, seconds: usize) -> Ring {
    let bytes = bits as usize / 8 * seconds * 5 / 4;
    Ring::new(bytes, seconds * rate as usize * 2)
}

fn save(clip: &Clip, wanted: &Wanted, told: &mut Vec<Child>) {
    let started = monotonic();
    let folder = file::folder();
    match folder.and_then(|to| file::save(&to, &wanted.title, &local(), clip)) {
        Ok(path) => {
            let took = monotonic().saturating_sub(started);
            crate::log!(Level::Info, "clip saved in {took:?}: {}", path.display());
            let name = path.file_name().map(Path::new).unwrap_or(&path);
            tell(told, "Clip saved", &name.to_string_lossy());
        }
        Err(error) => {
            crate::log!(Level::Warn, "a clip is not saved: {error}");
            tell(told, "Clip not saved", &error.to_string());
        }
    }
}

/// Runs until xic closes the input, or the monitor changes too much.
pub fn run(wanted: &Wanted) -> io::Result<()> {
    let socket = trusted::given()?;
    let mut orders = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    orders.set_nonblocking(true)?;
    let bits = u64::from(wanted.megabits) * 1_000_000;
    let mut live = Live::open(socket, &wanted.connector, false, bits, wanted.rate)?;
    let (seconds, rate) = (wanted.seconds as usize + SPARE, live.rate());
    let mut ring = ring(bits, rate, seconds);
    let hearing = hearing(wanted.sound, &wanted.game, &wanted.title, seconds);
    crate::log!(
        Level::Info,
        "keeping the last {} s at {rate} pictures each of {}",
        wanted.seconds,
        wanted.title
    );
    let (mut paused, mut told) = (false, Vec::new());
    let mut pace = Pace::new(rate, monotonic());
    let mut polled = PollSet::default();
    loop {
        let now = monotonic();
        let mut wait = None;
        if !paused && !live.waiting() {
            wait = pace.wait(now);
            if wait.is_none() {
                live.ask()?;
                pace.begun(now);
            }
        }
        polled.clear();
        polled.watch(orders.as_fd(), false);
        polled.watch(live.as_fd(), live.unsent());
        polled.wait(wait)?;
        let keep = |bytes: &[u8], key, at| ring.push(bytes, key, at);
        if polled.readable(1) && !live.read((!paused).then_some(keep))? {
            return Err(io::Error::other(
                "the monitor changed: what was kept is gone",
            ));
        }
        if !polled.readable(0) {
            continue;
        }
        let mut order = [0];
        match orders.read(&mut order) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(error),
        }
        match order[0] {
            SAVE => {
                let clip = Clip {
                    ring: &ring,
                    length: Duration::from_secs(wanted.seconds.into()),
                    size: live.size(),
                    parameters: live.parameters(),
                    rate,
                    hearing: hearing.as_ref(),
                };
                save(&clip, wanted, &mut told);
            }
            PAUSE => paused = true,
            RESUME => {
                paused = false;
                live.restart();
                if let Some(hearing) = &hearing {
                    hearing.restart();
                }
                pace = Pace::new(rate, monotonic());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: [&str; 9]) -> Result<Wanted, String> {
        Wanted::parse(&args.map(str::to_owned))
    }

    /// The usual arguments with the one at `index` as `value`.
    fn with(index: usize, value: &str) -> Result<Wanted, String> {
        let mut args = [
            "eDP-1", "30", "60", "120", "all", "off", "a", "77", "A game",
        ];
        args[index] = value;
        parse(args)
    }

    #[test]
    fn what_is_told_last_is_said_before_the_program_ends() {
        let dir = crate::scratch::Scratch::beside_the_tests("told");
        let said = dir.join("said");
        let mut command = Command::new("sh");
        command
            .args(["-c", "sh -c : && echo saved > \"$0\""])
            .arg(&said);
        all_told(vec![Child::spawn(command).unwrap()]);
        assert_eq!(std::fs::read_to_string(&said).unwrap(), "saved\n");
    }

    #[test]
    fn accepts_what_xic_asks_for() {
        let wanted = with(0, "eDP-1").unwrap();
        assert_eq!(
            (wanted.seconds, wanted.megabits, wanted.rate),
            (30, 60, 120)
        );
        assert_eq!((&*wanted.connector, &*wanted.title), ("eDP-1", "A game"));
        assert_eq!(wanted.game.process, Some(77));
        let sound = |index, value| {
            with(index, value)
                .unwrap()
                .sound
                .map(|w| (w.all, w.microphone))
        };
        assert_eq!(sound(4, "off"), None);
        assert_eq!(sound(4, "game"), Some((false, false)));
        assert_eq!(sound(5, "on"), Some((true, true)));
        assert_eq!(with(7, "0").unwrap().game.process, None);
    }

    #[test]
    fn rejects_no_length_too_much_and_too_little_said() {
        assert!(with(1, "0").is_err());
        assert!(with(2, "201").is_err());
        assert!(with(3, "90").is_err());
        assert!(with(3, "0").is_err());
        assert!(with(4, "loud").is_err());
        assert!(Wanted::parse(&["eDP-1".to_owned()]).is_err());
    }
}
