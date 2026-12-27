//! The keyboard layouts and what Caps Lock is, on hardware: nested, clients
//! have the host's keymap. The desktop only holds what is chosen; the event
//! loop has the keymap made (`event_loop/keymap.rs`).

use super::{Change, Key};
use crate::desktop::Desktop;
use crate::input::layouts::{Caps, Chosen, Layouts};

pub(super) const KEYS: [Key; 2] = [
    Key {
        name: "keyboard-layouts",
        shape: "text",
        takes: "up to 4 layouts, each once, as us,se or us(dvorak),de: Mod+Space goes round them",
        read: |v| Layouts::parse(v).map(Change::KeyboardLayouts),
        show: |now| now.keymap.layouts.to_string(),
    },
    Key {
        name: "caps-lock",
        shape: "choice escape caps ctrl super backspace none",
        takes: "escape, caps, ctrl, super, backspace or none: what Caps Lock is",
        read: |v| Caps::parse(v).map(Change::CapsLock),
        show: |now| now.keymap.caps.name().to_owned(),
    },
];

/// The keymap that is wanted, and whether that was said since it was last
/// asked for.
#[derive(Debug, Default)]
pub(in crate::desktop) struct Keymap {
    chosen: Chosen,
    said: bool,
}

impl Desktop {
    /// The keyboard layouts and Caps Lock as they are set.
    pub fn keymap(&self) -> &Chosen {
        &self.keymap.chosen
    }

    /// Whether those were set since the last call, if only to what they were:
    /// what could not be had then may be there now.
    pub fn take_keymap_ask(&mut self) -> bool {
        std::mem::take(&mut self.keymap.said)
    }

    pub(super) fn choose_layouts(&mut self, layouts: Layouts) {
        (self.keymap.chosen.layouts, self.keymap.said) = (layouts, true);
    }

    pub(super) fn choose_caps(&mut self, caps: Caps) {
        (self.keymap.chosen.caps, self.keymap.said) = (caps, true);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use layout::Size;

    use super::super::read;
    use super::*;
    use crate::backend::Event;
    use crate::desktop::Options;
    use crate::input::bindings::key;

    #[test]
    fn accepts_layouts_and_each_choice_for_caps_lock() {
        let two = Layouts::parse("us(dvorak),de").unwrap();
        let said = read("keyboard-layouts", "us(dvorak), de");
        assert_eq!(said, Ok(Change::KeyboardLayouts(two)));
        for choice in KEYS[1].shape.split(' ').skip(1) {
            let caps = Caps::parse(choice).expect(choice);
            assert_eq!(read("caps-lock", choice), Ok(Change::CapsLock(caps)));
        }
    }

    #[test]
    fn rejects_what_is_neither() {
        for value in ["", "us;se", "us,us", "a,b,c,d,e"] {
            assert!(read("keyboard-layouts", value).is_err(), "{value:?}");
        }
        for value in ["", "on", "caps:escape"] {
            assert!(read("caps-lock", value).is_err(), "{value:?}");
        }
    }

    #[test]
    fn what_is_chosen_is_asked_for_once_and_again_when_set_again() {
        let mut desktop = Desktop::new(Options::default());
        assert!(!desktop.take_keymap_ask(), "a session starts with these");
        assert_eq!(desktop.keymap(), &Chosen::default());
        for _ in 0..2 {
            desktop.change(Change::CapsLock(Caps::Control));
            assert_eq!(desktop.keymap().caps, Caps::Control);
            assert!(desktop.take_keymap_ask());
            assert!(!desktop.take_keymap_ask());
        }
        desktop.change(Change::KeyboardLayouts(Layouts::parse("de").unwrap()));
        assert!(desktop.take_keymap_ask());
        assert_eq!(desktop.keymap().caps, Caps::Control);
        let listed = desktop.settings();
        assert!(listed.contains("\nkeyboard-layouts de  "), "{listed}");
        assert!(listed.contains("\ncaps-lock ctrl  "), "{listed}");
    }

    #[test]
    fn caps_lock_leaves_a_panel_only_while_it_is_escape() {
        for (caps, leaves) in [(Caps::Escape, true), (Caps::Control, false)] {
            let mut desktop = Desktop::new(Options {
                demo: 1,
                ..Options::default()
            });
            let send = |desktop: &mut Desktop, event| desktop.handle(event, Duration::ZERO);
            send(&mut desktop, Event::Resized(Size { w: 1000, h: 600 }));
            desktop.change(Change::CapsLock(caps));
            desktop.toggle_recording();
            assert!(desktop.picking());
            let press = Event::Key {
                code: key::CAPSLOCK,
                pressed: true,
            };
            send(&mut desktop, press);
            assert_eq!(desktop.picking(), !leaves, "{caps:?}");
        }
    }
}
