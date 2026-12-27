//! The program that keeps a game's last seconds (`backend/clip`): started
//! when a game is first played with clips on, and there until its window is
//! gone. It keeps nothing new while the game is not what the user looks at,
//! so that the desktop gets into no clip, but what it has can still be saved.
//! It hears of all this by single bytes, and ends when nobody holds the other
//! end.

use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Stdio;

use layout::WindowId;

use crate::backend::clip::{PAUSE, RESUME, SAVE};
use crate::backend::control::peer;
use crate::backend::spawn::Spawner;
use crate::backend::trusted;
use crate::config;
use crate::event_loop::EventLoop;
use crate::log::Level;
use crate::server::{Trust, WindowRef};

/// The log's name for the program.
const NAME: &str = "the program that keeps clips";

pub(super) enum Link {
    To(UnixStream),
    /// Headless: only noted.
    Noted(Vec<u8>),
}

struct Keeping {
    window: WindowId,
    link: Link,
    paused: bool,
}

#[derive(Default)]
pub(in crate::event_loop) struct Clips {
    keeping: Option<Keeping>,
    /// The game whose program ended by itself: not tried again.
    given_up: Option<WindowId>,
}

impl Link {
    pub fn tell(&mut self, order: u8) -> io::Result<()> {
        match self {
            Link::To(socket) => socket.write_all(&[order]),
            Link::Noted(orders) => {
                orders.push(order);
                Ok(())
            }
        }
    }
}

impl EventLoop {
    /// What the program was told, where it is only noted: none runs without.
    pub fn clip_orders(&self) -> Option<&[u8]> {
        match &self.gaming.clips.keeping.as_ref()?.link {
            Link::Noted(orders) => Some(orders),
            Link::To(_) => None,
        }
    }

    /// `played` is the fullscreen game with the focus, if one is.
    pub(super) fn follow_clips(&mut self, played: Option<(WindowId, WindowRef)>) {
        let asked = self.desktop.take_clip_ask();
        let set = self.desktop.clips();
        let played = played.filter(|_| !self.server.locked());
        let of = played.map(|(window, _)| window);
        let clips = &mut self.gaming.clips;
        if clips.given_up.is_some_and(|w| !self.desktop.has_window(w)) || !set.on {
            clips.given_up = None;
        }
        let over = clips.keeping.as_ref().is_some_and(|k| {
            let other = of.is_some_and(|w| w != k.window);
            !set.on || other || !self.desktop.has_window(k.window)
        });
        if over {
            clips.keeping = None;
        }
        if let Some(keeping) = &mut clips.keeping
            && keeping.paused != of.is_none()
        {
            keeping.paused = of.is_none();
            let order = if keeping.paused { PAUSE } else { RESUME };
            self.tell_clips(order);
        }
        if let Some((window, client)) = played
            && set.on
            && self.gaming.clips.keeping.is_none()
            && self.gaming.clips.given_up != Some(window)
        {
            self.keep_clips(window, client);
        }
        if asked && !self.tell_clips(SAVE) {
            self.say_no_clip(set.on);
        }
    }

    /// Whether the program was there to hear `order`.
    fn tell_clips(&mut self, order: u8) -> bool {
        let clips = &mut self.gaming.clips;
        let Some(keeping) = &mut clips.keeping else {
            return false;
        };
        let Err(error) = keeping.link.tell(order) else {
            return true;
        };
        crate::log!(Level::Warn, "{NAME} does not listen: {error}");
        clips.given_up = Some(keeping.window);
        clips.keeping = None;
        false
    }

    fn keep_clips(&mut self, window: WindowId, client: WindowRef) {
        let Some(connector) = self
            .desktop
            .focused_monitor()
            .map(|m| m.name().connector.clone())
        else {
            return;
        };
        let set = self.desktop.clips();
        let title = self.server.title(client).unwrap_or_default().to_owned();
        let app_id = self.server.app_id(client).unwrap_or_default().to_owned();
        let process = self.server.program(client);
        let process = process.and_then(|socket| peer::process(socket).ok());
        let numbers = [set.seconds, set.megabits, set.rate, process.unwrap_or(0)];
        let [seconds, megabits, rate, process] = numbers.map(|n| n.to_string());
        let voice = if set.microphone { "on" } else { "off" };
        let mut argv = config::CLIP.to_vec();
        argv.extend([connector.as_str(), &seconds, &megabits, &rate]);
        argv.extend([set.sound.word(), voice, &app_id, &process, &title]);
        let clips = |event_loop: &mut Self, link| {
            event_loop.gaming.clips.keeping = Some(Keeping {
                window,
                link,
                paused: false,
            });
        };
        // Known of first: taking in its connection comes by here again.
        let connected = match self.start_recorder(NAME, &argv) {
            Ok((link, None)) => {
                clips(self, link);
                Ok(())
            }
            Ok((link, Some(socket))) => {
                clips(self, link);
                // It may capture, and nothing else that is not everyone's.
                self.connect_as(socket, Trust::Portal).map(drop)
            }
            Err(error) => Err(error),
        };
        if let Err(error) = connected {
            crate::log!(Level::Warn, "no clips of this game: {error}");
            self.gaming.clips.keeping = None;
            self.gaming.clips.given_up = Some(window);
        }
    }

    /// Starts `argv` with a socket to capture through and one it is told by.
    pub(super) fn start_recorder(
        &mut self,
        name: &'static str,
        argv: &[&str],
    ) -> io::Result<(Link, Option<UnixStream>)> {
        if matches!(self.spawner, Spawner::Keep(_)) {
            self.spawner.start(argv, |_| ())?;
            return Ok((Link::Noted(Vec::new()), None));
        }
        let (ours, theirs) = UnixStream::pair()?;
        // A byte now and then: full, the program is stuck.
        ours.set_nonblocking(true)?;
        let around = self.surroundings();
        let (child, socket) = trusted::start(argv, |command| {
            around(command);
            command.stdin(Stdio::from(OwnedFd::from(theirs)));
        })?;
        drop(around);
        // It ends by itself, and is collected then.
        self.leave(name, child);
        Ok((Link::To(ours), Some(socket)))
    }

    /// The key was pressed and there is nothing to save.
    fn say_no_clip(&mut self, on: bool) {
        let why = match on {
            true if self.gaming.clips.given_up.is_some() => {
                "The recorder does not run: xic's log says why."
            }
            true => "Only a fullscreen game's last seconds are kept.",
            false => "Clips are off: switch them on in the settings, or with xic set clips on.",
        };
        self.say("No clip saved", why);
    }

    /// Tells the user something, in a notification.
    pub(in crate::event_loop) fn say(&mut self, title: &str, why: &str) {
        let mut argv = config::CLIP_TELLER.to_vec();
        argv.extend([title, why]);
        let listener = &self.listener;
        let started = self.spawner.start(&argv, |command| {
            if let Some(listener) = listener {
                listener.child_environment(command);
            }
        });
        match started {
            Ok(Some(shell)) => self.leave("the shell that tells the user", shell),
            Ok(None) => {}
            Err(error) => crate::log!(Level::Warn, "{}: {error}", argv[0]),
        }
    }
}
