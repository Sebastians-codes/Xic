//! The keymap of the layouts the user chose, on hardware: xic embeds that of
//! the usual ones, and has the system's compiler make any other. Until one is
//! there, and if none comes of it, the one before stays in use.

use std::io;
use std::os::fd::AsFd;
use std::time::Duration;

use super::EventLoop;
use super::sources::Source;
use crate::backend::xkbcli::Compiling;
use crate::input::keymap;
use crate::input::layouts::Chosen;
use crate::log::Level;

/// The system's keymap compiler, and its name for the log.
const COMPILER: &[&str] = &["xkbcli", "compile-keymap"];
const NAME: &str = "xkbcli";
/// It takes some 5 ms; one that has not ended by now never will.
const PATIENCE: Duration = Duration::from_secs(5);

struct Underway {
    of: Chosen,
    compiling: Compiling,
    until: Duration,
}

pub(super) struct Keymaps {
    /// What the keymap in use was made of.
    used: Chosen,
    underway: Option<Underway>,
    compiler: &'static [&'static str],
}

impl Default for Keymaps {
    fn default() -> Self {
        Keymaps {
            used: Chosen::default(),
            underway: None,
            compiler: COMPILER,
        }
    }
}

impl EventLoop {
    /// Goes after the keymap the settings ask for, if they were just set.
    pub(super) fn follow_keymap(&mut self) {
        if !self.desktop.take_keymap_ask() || !self.reads_devices() {
            return;
        }
        if let Some(old) = self.keymaps.underway.take() {
            self.end(NAME, old.compiling.give_up());
            self.rest.closed();
        }
        let of = self.desktop.keymap().clone();
        if of == self.keymaps.used {
            return;
        }
        if of == Chosen::default() {
            return self.use_chosen(of, Ok(keymap::KEYMAP.to_owned()));
        }
        let arguments = of.arguments();
        match Compiling::start(self.keymaps.compiler, &arguments, keymap::LONGEST) {
            Ok(compiling) => {
                let until = self.now().saturating_add(PATIENCE);
                self.keymaps.underway = Some(Underway {
                    of,
                    compiling,
                    until,
                });
            }
            Err(error) => self.use_chosen(of, Err(error)),
        }
    }

    /// The compiler has ended, or had long enough to.
    fn hear_compiler(&mut self, ended: bool) {
        let Some(done) = self.keymaps.underway.take() else {
            return;
        };
        let text = match ended {
            true => done.compiling.finish(),
            false => {
                self.end(NAME, done.compiling.give_up());
                Err(io::ErrorKind::TimedOut.into())
            }
        };
        self.use_chosen(done.of, text);
    }

    /// Puts the keymap `text` in use, compiled for what was chosen, or says
    /// why there is none.
    fn use_chosen(&mut self, of: Chosen, text: io::Result<String>) {
        let changed = text.and_then(|text| {
            let keys = keymap::modifiers(&text, of.layouts.count());
            let keys = keys.ok_or(io::ErrorKind::InvalidData)?;
            let before = self.keymaps.used.layouts.clone();
            let stays = |group| of.layouts.stays(&before, group);
            self.change_keymap(&text, (keys, of.caps), stays)
        });
        let error = match changed {
            Ok(()) => {
                crate::log!(Level::Info, "keyboard layouts: {}", of.layouts);
                return self.keymaps.used = of;
            }
            Err(error) => error,
        };
        crate::log!(Level::Warn, "no keymap for {}: {error}", of.layouts);
        let why = match error.kind() {
            io::ErrorKind::NotFound => {
                "xkbcli, which makes keymaps, is not installed: it is part of libxkbcommon."
                    .to_owned()
            }
            _ => format!("No keymap came of {}: xic's log says why.", of.layouts),
        };
        self.say("The keyboard stays as it was", &why);
    }
}

pub(super) const KEYMAP: Source = Source {
    inputs_only: true,
    closes: true,
    watch: |event_loop| {
        if let Some(underway) = &event_loop.keymaps.underway {
            event_loop.polled.watch(underway.compiling.as_fd(), false);
        }
    },
    due: |event_loop| event_loop.keymaps.underway.as_ref().map(|u| u.until),
    ready: |event_loop, entries| {
        let ended = entries.start < entries.end && event_loop.polled.readable(entries.start);
        event_loop.hear_compiler(ended);
    },
};

#[cfg(test)]
mod tests;
