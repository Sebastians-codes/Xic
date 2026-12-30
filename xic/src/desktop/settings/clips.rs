//! The settings of games' clips.

use super::{Change, Key, on_off, switch};
use crate::config::{CLIP_RATES, ClipSound};
use crate::desktop::clips::Tune;
use crate::input::shortcut::Shortcut;

const SECONDS: std::ops::RangeInclusive<u32> = 10..=120;
const NONE: &str = "none";
const MEGABITS: std::ops::RangeInclusive<u32> = 10..=100;

pub(super) const KEYS: [Key; 11] = [
    Key {
        name: "clips",
        shape: "choice off on",
        takes: "on (a fullscreen game's last seconds are kept, to be saved) or off",
        read: |v| switch(v).map(Tune::On).map(Change::Clips),
        show: |now| on_off(now.clips.on),
    },
    Key {
        name: "clip-key",
        shape: "text",
        takes: "a free key such as F9, Alt+F10 or Mod+Shift+P, or none",
        read: |v| key(v).map(Tune::Key).map(Change::Clips),
        show: |now| said(now.clips.key),
    },
    Key {
        name: "record-key",
        shape: "text",
        takes: "a free key, or none; it records a window, an area or a screen, and ends that",
        read: |v| key(v).map(Tune::RecordKey).map(Change::Clips),
        show: |now| said(now.clips.record_key),
    },
    Key {
        name: "clip-seconds",
        shape: "number 10 120 5",
        takes: "10 to 120, from the next game on",
        read: |v| within(v, SECONDS).map(Tune::Seconds).map(Change::Clips),
        show: |now| now.clips.seconds.to_string(),
    },
    Key {
        name: "clip-megabits",
        shape: "number 10 100 10",
        takes: "megabits a second, 10 to 100, from the next game on",
        read: |v| within(v, MEGABITS).map(Tune::Megabits).map(Change::Clips),
        show: |now| now.clips.megabits.to_string(),
    },
    Key {
        name: "clip-rate",
        shape: "choice 30 60 120",
        takes: "30, 60 or 120 pictures a second, from the next game on",
        read: |v| rate(v).map(Tune::Rate).map(Change::Clips),
        show: |now| now.clips.rate.to_string(),
    },
    Key {
        name: "clip-sound",
        shape: "choice all game off",
        takes: "all (every program's, each apart), game or off, from the next game on",
        read: |v| sound(v).map(Tune::Sound).map(Change::Clips),
        show: |now| now.clips.sound.word().to_owned(),
    },
    Key {
        name: "clip-microphone",
        shape: "choice off on",
        takes: "on (your voice too, apart from the rest) or off, from the next game on",
        read: |v| switch(v).map(Tune::Microphone).map(Change::Clips),
        show: |now| on_off(now.clips.microphone),
    },
    Key {
        name: "sound-clips",
        shape: "choice off on",
        takes: "on (the last seconds of all sound are kept, game or not) or off",
        read: |v| switch(v).map(Tune::Sounds).map(Change::Clips),
        show: |now| on_off(now.clips.sounds),
    },
    Key {
        name: "sound-key",
        shape: "text",
        takes: "a free key, or none; it saves the last seconds of sound",
        read: |v| key(v).map(Tune::SoundKey).map(Change::Clips),
        show: |now| said(now.clips.sound_key),
    },
    Key {
        name: "sound-microphone",
        shape: "choice off on",
        takes: "on (your voice too, in what is only sound) or off",
        read: |v| {
            let on = switch(v).map(Tune::SoundMicrophone);
            on.map(Change::Clips)
        },
        show: |now| on_off(now.clips.sound_microphone),
    },
];

/// A key, or that there is none.
fn key(text: &str) -> Option<Option<Shortcut>> {
    match text {
        NONE => Some(None),
        text => Shortcut::parse(text).map(Some),
    }
}

fn said(key: Option<Shortcut>) -> String {
    key.map_or(NONE.to_owned(), |key| key.to_string())
}

fn rate(text: &str) -> Option<u32> {
    text.parse().ok().filter(|n| CLIP_RATES.contains(n))
}

fn sound(text: &str) -> Option<ClipSound> {
    let all = [ClipSound::All, ClipSound::Game, ClipSound::None];
    all.into_iter().find(|s| s.word() == text)
}

fn within(text: &str, range: std::ops::RangeInclusive<u32>) -> Option<u32> {
    text.parse().ok().filter(|n| range.contains(n))
}

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;

    #[test]
    fn accepts_a_free_key_and_the_ends_of_the_ranges() {
        let key = Shortcut::parse("Alt+F10").unwrap();
        assert_eq!(
            read("clip-key", "alt+f10"),
            Ok(Change::Clips(Tune::Key(Some(key))))
        );
        assert_eq!(read("clip-key", "none"), Ok(Change::Clips(Tune::Key(None))));
        assert_eq!(read("clips", "on"), Ok(Change::Clips(Tune::On(true))));
        assert_eq!(
            read("clip-seconds", "120"),
            Ok(Change::Clips(Tune::Seconds(120)))
        );
        assert_eq!(
            read("clip-megabits", "10"),
            Ok(Change::Clips(Tune::Megabits(10)))
        );
        for rate in CLIP_RATES {
            assert_eq!(
                read("clip-rate", &rate.to_string()),
                Ok(Change::Clips(Tune::Rate(rate)))
            );
        }
        assert_eq!(
            read("clip-sound", "game"),
            Ok(Change::Clips(Tune::Sound(ClipSound::Game)))
        );
        assert_eq!(
            read("clip-microphone", "on"),
            Ok(Change::Clips(Tune::Microphone(true)))
        );
        assert_eq!(
            read("sound-key", "F8"),
            Ok(Change::Clips(Tune::SoundKey(Shortcut::parse("F8"))))
        );
        assert_eq!(
            read("sound-clips", "on"),
            Ok(Change::Clips(Tune::Sounds(true)))
        );
    }

    #[test]
    fn rejects_a_key_for_typing_and_numbers_beyond() {
        for (key, value) in [
            ("clip-key", "g"),
            ("clips", "yes"),
            ("clip-seconds", "121"),
            ("clip-seconds", "9"),
            ("clip-megabits", "101"),
            ("clip-rate", "90"),
            ("clip-rate", "0"),
            ("clip-sound", "on"),
            ("clip-microphone", "all"),
            ("sound-key", "a"),
            ("sound-clips", "game"),
            ("sound-microphone", "1"),
        ] {
            assert!(read(key, value).is_err(), "{key} {value}");
        }
    }
}
