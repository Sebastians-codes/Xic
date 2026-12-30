//! What the user has keys do instead of what they do as xic comes
//! (`input/binds.rs`), and which keys that leaves for whatever has a setting
//! for its own.

use super::{Change, Key};
use crate::desktop::Desktop;
use crate::desktop::clips::Tune;
use crate::input::binds::Binds;

const NAME: &str = "binds";

pub(super) const KEYS: [Key; 1] = [Key {
    name: NAME,
    shape: "text",
    takes: "none, or what keys do instead, as \"Mod+X=close Mod+Q=none\"",
    read: |v| Binds::parse(v).ok().map(Change::Binds),
    show: |now| now.binds.to_string(),
}];

/// What is wrong with a value of this setting: it is too long for all of it
/// to be said again.
pub(super) fn why(name: &str, value: &str) -> Option<String> {
    Binds::parse(value).err().filter(|_| name == NAME)
}

impl Desktop {
    /// Why a key cannot be what `change` has it for: it does something as
    /// things are.
    pub(super) fn in_use(&self, change: &Change) -> Option<String> {
        let keys = match change {
            Change::Clips(Tune::Key(key) | Tune::RecordKey(key) | Tune::SoundKey(key)) => {
                key.as_slice()
            }
            Change::ShellKeys(all) => all,
            _ => return None,
        };
        keys.iter().find_map(|&key| self.taken(key))
    }
}

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;
    use crate::desktop::Options;

    fn desktop(binds: &str) -> Desktop {
        let mut desktop = Desktop::new(Options::default());
        let change = desktop.read_setting(NAME, binds).unwrap();
        desktop.change(change);
        desktop
    }

    #[test]
    fn accepts_changes_and_shows_them_as_they_were_set() {
        let desktop = desktop("Mod+X=close Mod+Q=none");
        let shown = "binds Mod+X=close Mod+Q=none    (";
        assert!(desktop.settings().lines().any(|l| l.starts_with(shown)));
    }

    #[test]
    fn rejects_a_change_that_means_nothing_and_says_which() {
        let why = read(NAME, "Mod+X=close Mod+Y=dance").unwrap_err();
        assert!(why.starts_with("\"Mod+Y=dance\": a key can do"), "{why}");
        let why = read("clip-key", "g").unwrap_err();
        assert!(why.starts_with("clip-key takes"), "{why}");
    }

    #[test]
    fn a_key_that_was_given_up_can_be_a_clip_s_or_the_shell_s() {
        let settings = ["clip-key", "record-key", "sound-key", "shell-keys"];
        let usual = desktop("none");
        let freed = desktop("Mod+Q=none F9=close");
        for name in &settings[..3] {
            assert!(freed.read_setting(name, "none").is_ok(), "{name}");
        }
        for name in settings {
            let why = usual.read_setting(name, "Mod+Q").unwrap_err();
            assert_eq!(why, "Mod+Q is taken: close", "{name}");
            assert!(freed.read_setting(name, "Mod+Q").is_ok(), "{name}");
            // And the other way round.
            assert!(usual.read_setting(name, "F9").is_ok(), "{name}");
            let why = freed.read_setting(name, "F9").unwrap_err();
            assert_eq!(why, "F9 is taken: close", "{name}");
        }
    }
}
