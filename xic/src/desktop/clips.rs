//! Clips of games as the user has them: whether they are made, how long, how
//! good and on which key. Making one is `event_loop/game/clip.rs`'s.

use super::Desktop;
use crate::config::{self, ClipSound};
use crate::input::bindings::Held;
use crate::input::shortcut::Shortcut;

/// A setting of clips and its new value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tune {
    On(bool),
    /// `None`: no key does it.
    Key(Option<Shortcut>),
    RecordKey(Option<Shortcut>),
    Seconds(u32),
    Megabits(u32),
    Rate(u32),
    Sound(ClipSound),
    Microphone(bool),
    Sounds(bool),
    SoundKey(Option<Shortcut>),
    SoundMicrophone(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub key: Option<Shortcut>,
    /// The one that records anything.
    pub record_key: Option<Shortcut>,
    pub seconds: u32,
    /// A second's worth of pictures.
    pub megabits: u32,
    /// Pictures a second.
    pub rate: u32,
    pub sound: ClipSound,
    /// With the user's voice.
    pub microphone: bool,
    /// Sound alone is kept too, game or not, for as long as a clip, and what
    /// saves it. Whether with the voice holds for all recorded without pictures.
    pub sounds: bool,
    pub sound_key: Option<Shortcut>,
    pub sound_microphone: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            on: config::CLIPS,
            key: Some(Shortcut::save_clip()),
            record_key: Some(Shortcut::record()),
            seconds: config::CLIP_SECONDS,
            megabits: config::CLIP_MEGABITS,
            rate: config::CLIP_RATE,
            sound: config::CLIP_SOUND,
            microphone: config::CLIP_MICROPHONE,
            sounds: config::SOUND_CLIPS,
            sound_key: Some(Shortcut::save_sound()),
            sound_microphone: config::SOUND_MICROPHONE,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Clips {
    pub set: Settings,
    /// The key was pressed.
    pub asked: bool,
    /// That for sound alone was.
    pub sound_asked: bool,
}

impl Clips {
    /// Off, a key without Mod is the programs'.
    pub fn takes(&self, code: u32, held: Held) -> bool {
        is(self.set.key, code, held) && (self.set.on || held.logo)
    }

    /// The same of the key for sound alone.
    pub fn takes_for_sound(&self, code: u32, held: Held) -> bool {
        is(self.set.sound_key, code, held) && (self.set.sounds || held.logo)
    }

    pub fn records(&self, code: u32, held: Held) -> bool {
        is(self.set.record_key, code, held)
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
            Tune::Sounds(on) => self.set.sounds = on,
            Tune::SoundKey(key) => self.set.sound_key = key,
            Tune::SoundMicrophone(on) => self.set.sound_microphone = on,
        }
    }
}

fn is(key: Option<Shortcut>, code: u32, held: Held) -> bool {
    key.is_some_and(|key| key.is(code, held))
}

impl Desktop {
    pub fn clips(&self) -> Settings {
        self.clips.set
    }

    /// Whether a clip was asked for since the last call.
    pub fn take_clip_ask(&mut self) -> bool {
        std::mem::take(&mut self.clips.asked)
    }

    /// Whether the last sound was asked for since the last call.
    pub fn take_sound_ask(&mut self) -> bool {
        std::mem::take(&mut self.clips.sound_asked)
    }

    /// Whether `window` is still a client's.
    pub fn has_window(&self, window: layout::WindowId) -> bool {
        self.clients.is_client(window)
    }
}
