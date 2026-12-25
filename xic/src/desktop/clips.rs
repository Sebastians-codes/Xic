//! Clips of games as the user has them: whether they are made, how long, how
//! good and on which key. Making one is `event_loop/game/clip.rs`'s.

use super::Desktop;
use crate::config::{self, ClipSound};
use crate::input::shortcut::Shortcut;

/// A setting of clips and its new value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tune {
    On(bool),
    Key(Shortcut),
    RecordKey(Shortcut),
    Seconds(u32),
    Megabits(u32),
    Rate(u32),
    Sound(ClipSound),
    Microphone(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub key: Shortcut,
    /// The one that records anything.
    pub record_key: Shortcut,
    pub seconds: u32,
    /// A second's worth of pictures.
    pub megabits: u32,
    /// Pictures a second.
    pub rate: u32,
    pub sound: ClipSound,
    /// With the user's voice.
    pub microphone: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: config::CLIPS,
            key: Shortcut::save_clip(),
            record_key: Shortcut::record(),
            seconds: config::CLIP_SECONDS,
            megabits: config::CLIP_MEGABITS,
            rate: config::CLIP_RATE,
            sound: config::CLIP_SOUND,
            microphone: config::CLIP_MICROPHONE,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Clips {
    pub set: Settings,
    /// The key was pressed.
    pub asked: bool,
}

impl Clips {
    /// Off, a key without Mod is the programs'.
    pub fn takes(&self, code: u32, held: crate::input::bindings::Held) -> bool {
        self.set.key.is(code, held) && (self.set.on || held.logo)
    }

    pub fn tune(&mut self, tune: Tune) {
        match tune {
            Tune::On(on) => self.set.on = on,
            Tune::Key(key) => self.set.key = key,
            Tune::RecordKey(key) => self.set.record_key = key,
            Tune::Seconds(seconds) => self.set.seconds = seconds,
            Tune::Megabits(megabits) => self.set.megabits = megabits,
            Tune::Rate(rate) => self.set.rate = rate,
            Tune::Sound(sound) => self.set.sound = sound,
            Tune::Microphone(on) => self.set.microphone = on,
        }
    }
}

impl Desktop {
    pub fn clips(&self) -> Settings {
        self.clips.set
    }

    /// Whether a clip was asked for since the last call.
    pub fn take_clip_ask(&mut self) -> bool {
        std::mem::take(&mut self.clips.asked)
    }

    /// Whether `window` is still a client's.
    pub fn has_window(&self, window: layout::WindowId) -> bool {
        self.clients.is_client(window)
    }
}
