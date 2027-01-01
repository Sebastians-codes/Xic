//! The settings as they are told, by `xic set` and to the shell, which also
//! hears what a normal run starts each at. Their names and what a value does
//! are the parent's.

use std::fmt::Write;

use super::{Now, keys};
use crate::config;
use crate::desktop::Desktop;
use crate::server::{SettingInfo, Snapshot};

impl Desktop {
    /// Every setting, as it is and as it may be: a line each.
    pub fn settings(&self) -> String {
        let now = self.settings_now();
        let mut text = String::new();
        for key in keys() {
            let value = (key.show)(&now);
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{} {value}    ({})", key.name, key.takes);
        }
        text
    }

    /// What each setting is in a normal run of xic, in the list's order: to
    /// be asked of a desktop nothing has changed yet. A run starts from this
    /// one with [`config::LOOK`] put on.
    pub(in crate::desktop) fn default_settings(&self) -> Vec<String> {
        let now = self.settings_now();
        keys()
            .map(|key| {
                let looks = config::LOOK.iter().find(|l| l.0 == key.name);
                looks.map_or_else(|| (key.show)(&now), |l| l.1.to_owned())
            })
            .collect()
    }

    pub(super) fn settings_now(&self) -> Now<'_> {
        Now {
            layout: self.layout.config(),
            look: &self.look,
            overlay: self.overlay_shown(),
            scale: self.scale_for_every(),
            screens: self.screens(),
            follows: self.follows_mouse,
            animations: self.animations(),
            direct: self.direct.on,
            fade: self.fades.duration,
            swipe: (self.swipes.speed, self.swipes.throw),
            focus_fade: self.fades.focus,
            colour_fade: self.fades.colours,
            fades: &self.fades,
            night: &self.night,
            reopens: self.reopens,
            floats: (self.clients.opens.float, &self.clients.opens.own),
            tap: self.tap.on,
            titlebars: self.clients.bars.on,
            game: &self.game.set,
            clips: self.clips.set,
            copies: &self.copying,
            shell_keys: self.shell_keys.all(),
            binds: &self.keys.binds,
            keymap: self.keymap(),
        }
    }

    /// Writes every setting into `into` for the shell, if any changed since
    /// it was last written there.
    pub(in crate::desktop) fn write_settings(&self, into: &mut Snapshot) {
        if into.settings_version == self.settings_version && !into.settings.is_empty() {
            return;
        }
        let now = self.settings_now();
        into.settings.clear();
        let each = keys().zip(&self.defaults);
        into.settings.extend(each.map(|(key, default)| SettingInfo {
            name: key.name,
            value: (key.show)(&now),
            default: default.clone(),
            takes: key.takes,
            shape: key.shape,
        }));
        into.settings_version = self.settings_version;
    }
}
