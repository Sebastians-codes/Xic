//! The program that keeps the last seconds of all sound
//! (`backend/clip/alone.rs`): there for as long as the user has that on, with
//! a game or without, locked or not. It is told to save by a byte, and ends
//! when nobody holds the other end.

use std::io;

use super::clip::Link;
use crate::backend::clip::SAVE;
use crate::config;
use crate::event_loop::EventLoop;
use crate::log::Level;
use crate::server::{ClientId, Trust};

/// The log's name for the program.
const NAME: &str = "the program that keeps sound";

/// What it is started for: how many seconds, and whether with the voice.
type Wanted = (u32, bool);

struct Keeping {
    wanted: Wanted,
    link: Link,
    /// It is connected for as long as it runs, and asks for nothing.
    client: Option<ClientId>,
}

#[derive(Default)]
pub(in crate::event_loop) struct Sounds {
    keeping: Option<Keeping>,
    /// It did not start, or ended by itself: tried again once asked for sound.
    given_up: bool,
}

impl EventLoop {
    /// What the program was told, where it is only noted: none runs without.
    pub fn sound_orders(&self) -> Option<&[u8]> {
        match &self.gaming.sounds.keeping.as_ref()?.link {
            Link::Noted(orders) => Some(orders),
            Link::To(_) => None,
        }
    }

    pub(super) fn follow_sounds(&mut self) {
        let asked = self.desktop.take_sound_ask();
        let set = self.desktop.clips();
        let wanted = set.sounds.then_some((set.seconds, set.sound_microphone));
        let sounds = &mut self.gaming.sounds;
        let client = sounds.keeping.as_ref().and_then(|k| k.client);
        if client.is_some_and(|c| self.server.client(c).is_none()) {
            crate::log!(Level::Warn, "{NAME} ended");
            (sounds.keeping, sounds.given_up) = (None, true);
        }
        if sounds
            .keeping
            .as_ref()
            .is_some_and(|k| Some(k.wanted) != wanted)
        {
            sounds.keeping = None;
        }
        sounds.given_up &= wanted.is_some();
        if asked && !self.save_sound() {
            self.say_no_sound(wanted.is_some());
            self.gaming.sounds.given_up = false;
        }
        let sounds = &self.gaming.sounds;
        if let Some(wanted) = wanted
            && sounds.keeping.is_none()
            && !sounds.given_up
            && let Err(error) = self.keep_sound(wanted)
        {
            crate::log!(Level::Warn, "no sound is kept: {error}");
            let sounds = &mut self.gaming.sounds;
            (sounds.keeping, sounds.given_up) = (None, true);
        }
    }

    /// Whether the program was there to hear of it.
    fn save_sound(&mut self) -> bool {
        let keeping = self.gaming.sounds.keeping.as_mut();
        keeping.is_some_and(|k| k.link.tell(SAVE).is_ok())
    }

    fn keep_sound(&mut self, wanted: Wanted) -> io::Result<()> {
        let seconds = wanted.0.to_string();
        let mut argv = config::SOUND.to_vec();
        argv.extend(["keep", &seconds, if wanted.1 { "on" } else { "off" }]);
        let (link, socket) = self.start_recorder(NAME, &argv)?;
        // Known of first: taking in its connection comes by here again.
        self.gaming.sounds.keeping = Some(Keeping {
            wanted,
            link,
            client: None,
        });
        let Some(socket) = socket else {
            return Ok(());
        };
        let client = self.connect_as(socket, Trust::Untrusted)?;
        if let Some(keeping) = &mut self.gaming.sounds.keeping {
            keeping.client = Some(client);
        }
        Ok(())
    }

    fn say_no_sound(&mut self, on: bool) {
        let why = match on {
            true => "It was not listening, and starts again now: xic's log says why.",
            false => "It is not kept: switch that on in xlip, or with xic set sound-clips on.",
        };
        self.say("No sound saved", why);
    }
}
