//! `xic clip`: the program xic starts beside a game to keep its last seconds
//! (`live`), told by single bytes on its input when to save them (`file`) and
//! when the game is not to be seen. It is a process of its own so that
//! encoding never holds up a frame, and ends when xic closes its input.

mod file;
mod hear;
mod live;
mod pace;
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
use crate::config::{CLIP_RATE, CLIP_TELLER};
use crate::log::Level;
use hear::{Hearing, Which};
use live::Live;
use pace::Pace;
use whose::Game;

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
            sound,
            voice,
            app_id,
            process,
            title,
        ] = args
        else {
            return Err("clip takes CONNECTOR SECONDS MEGABITS SOUND \
                        MICROPHONE APP-ID PROCESS TITLE"
                .to_owned());
        };
        let all = match sound.as_str() {
            "off" => None,
            "game" => Some(false),
            "all" => Some(true),
            _ => return Err(format!("clip: {sound:?} is not all, game or off")),
        };
        let microphone = voice == "on";
        let process = process.parse().ok().filter(|&p| p > 1);
        let number = |text: &str, most: u32| {
            let number = text.parse().ok().filter(|n| (1..=most).contains(n));
            number.ok_or_else(|| format!("clip: {text:?} is not 1 to {most}"))
        };
        Ok(Wanted {
            connector: connector.clone(),
            seconds: number(seconds, 600)?,
            megabits: number(megabits, 200)?,
            sound: all.map(|all| Which { all, microphone }),
            game: Game {
                app_id: app_id.clone(),
                process,
            },
            title: title.clone(),
        })
    }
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

/// Clips go on without sound where there is none to be had.
fn hearing(wanted: &Wanted) -> Option<Hearing> {
    let seconds = wanted.seconds as usize + live::SPARE;
    let which = wanted.sound?;
    let game = wanted.game.clone();
    connect()
        .and_then(|server| Hearing::begin(server, game, &wanted.title, which, seconds))
        .inspect_err(|error| crate::log!(Level::Warn, "clips have no sound: {error}"))
        .ok()
}

fn save(live: &Live, hearing: Option<&Hearing>, wanted: &Wanted, told: &mut Vec<Child>) {
    let started = monotonic();
    let clip = live.clip(Duration::from_secs(wanted.seconds.into()), hearing);
    let folder = file::folder();
    match folder.and_then(|to| file::save(&to, &wanted.title, &local(), &clip)) {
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
    let mut live = Live::open(socket, wanted)?;
    let hearing = hearing(wanted);
    crate::log!(
        Level::Info,
        "keeping the last {} s of {}",
        wanted.seconds,
        wanted.title
    );
    let (mut paused, mut told) = (false, Vec::new());
    let mut pace = Pace::new(CLIP_RATE, monotonic());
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
        if polled.readable(1) && !live.read(!paused)? {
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
            SAVE => save(&live, hearing.as_ref(), wanted, &mut told),
            PAUSE => paused = true,
            RESUME => {
                paused = false;
                live.restart();
                if let Some(hearing) = &hearing {
                    hearing.restart();
                }
                pace = Pace::new(CLIP_RATE, monotonic());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: [&str; 8]) -> Result<Wanted, String> {
        Wanted::parse(&args.map(str::to_owned))
    }

    /// The usual arguments with the one at `index` as `value`.
    fn with(index: usize, value: &str) -> Result<Wanted, String> {
        let mut args = ["eDP-1", "30", "60", "all", "off", "a", "77", "A game"];
        args[index] = value;
        parse(args)
    }

    #[test]
    fn accepts_what_xic_asks_for() {
        let wanted = with(0, "eDP-1").unwrap();
        assert_eq!((wanted.seconds, wanted.megabits), (30, 60));
        assert_eq!((&*wanted.connector, &*wanted.title), ("eDP-1", "A game"));
        assert_eq!(wanted.game.process, Some(77));
        let sound = |index, value| {
            with(index, value)
                .unwrap()
                .sound
                .map(|w| (w.all, w.microphone))
        };
        assert_eq!(sound(3, "off"), None);
        assert_eq!(sound(3, "game"), Some((false, false)));
        assert_eq!(sound(4, "on"), Some((true, true)));
        assert_eq!(with(6, "0").unwrap().game.process, None);
    }

    #[test]
    fn rejects_no_length_too_much_and_too_little_said() {
        assert!(with(1, "0").is_err());
        assert!(with(2, "201").is_err());
        assert!(with(3, "loud").is_err());
        assert!(Wanted::parse(&["eDP-1".to_owned()]).is_err());
    }
}
