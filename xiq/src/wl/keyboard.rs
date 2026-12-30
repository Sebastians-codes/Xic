//! Keyboard input for the launcher: the compositor's keymap (via
//! libxkbcommon, so every layout — us, se, AltGr, Shift — produces the right
//! text) and key repeat at the rate/delay the compositor asks for.
//!
//! Raw `wl_keyboard` events go in; [`crate::launcher::Key`]s come out.

use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use xkbcommon::xkb;

use crate::launcher::Key;

pub struct Keyboard {
    ctx: xkb::Context,
    keymap: Option<xkb::Keymap>,
    state: Option<xkb::State>,
    /// Repeats per second (0 = no repeat) and delay before the first.
    rate: i32,
    delay: Duration,
    /// The key being held and when it next repeats.
    held: Option<(u32, Instant)>,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            ctx: xkb::Context::new(xkb::CONTEXT_NO_FLAGS),
            keymap: None,
            state: None,
            rate: 25,
            delay: Duration::from_millis(600),
            held: None,
        }
    }
}

impl Keyboard {
    /// `wl_keyboard.keymap` (xkb v1 text format).
    pub fn set_keymap(&mut self, fd: OwnedFd, size: u32) {
        let km = unsafe {
            xkb::Keymap::new_from_fd(&self.ctx, fd, size as usize, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)
        };
        match km {
            Ok(Some(km)) => {
                self.state = Some(xkb::State::new(&km));
                self.keymap = Some(km);
            }
            _ => eprintln!("xiq: couldn't load the keymap"),
        }
    }

    /// `wl_keyboard.modifiers` (also carries the active layout group).
    pub fn set_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(s) = self.state.as_mut() {
            s.update_mask(depressed, latched, locked, 0, 0, group);
        }
    }

    /// `wl_keyboard.repeat_info`.
    pub fn set_repeat(&mut self, rate: i32, delay: i32) {
        self.rate = rate.max(0);
        self.delay = Duration::from_millis(delay.max(0) as u64);
    }

    /// A key went down (`key` = evdev code). Starts repeat if the key repeats.
    pub fn press(&mut self, key: u32) -> Option<Key> {
        let k = self.translate(key);
        let repeats = self.keymap.as_ref().is_some_and(|m| m.key_repeats(xkb::Keycode::new(key + 8)));
        self.held = (k.is_some() && repeats && self.rate > 0).then(|| (key, Instant::now() + self.delay));
        k
    }

    pub fn release(&mut self, key: u32) {
        if self.held.is_some_and(|(k, _)| k == key) {
            self.held = None;
        }
    }

    /// Keyboard focus left: stop repeating; modifiers are unknown now.
    pub fn leave(&mut self) {
        self.held = None;
        self.set_modifiers(0, 0, 0, 0);
    }

    /// Caps Lock is on.
    pub fn caps(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.mod_name_is_active(xkb::MOD_NAME_CAPS, xkb::STATE_MODS_LOCKED))
    }

    /// Ctrl is held (known only while one of our surfaces has keyboard
    /// focus — a widget gets it when clicked).
    pub fn ctrl(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE))
    }

    /// Whether Shift is held.
    pub fn shift(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE))
    }

    /// A niri-style bind combo for a pressed key with the modifiers held now
    /// (e.g. `Mod+Shift+Q`), for the Keybinds page's key capture. `None` for a
    /// pure modifier key, so holding Shift alone doesn't finalize a combo.
    /// `Mod` stands for Super (niri's TTY default).
    pub fn bind_combo(&self, key: u32) -> Option<String> {
        let s = self.state.as_ref()?;
        let sym = s.key_get_one_sym(xkb::Keycode::new(key + 8));
        if is_modifier_sym(sym) {
            return None;
        }
        let name = xkb::keysym_get_name(sym);
        let active = |n: &str| s.mod_name_is_active(n, xkb::STATE_MODS_EFFECTIVE);
        let mut mods: Vec<&str> = Vec::new();
        if active(xkb::MOD_NAME_LOGO) {
            mods.push("Mod");
        }
        if active(xkb::MOD_NAME_CTRL) {
            mods.push("Ctrl");
        }
        if active(xkb::MOD_NAME_ALT) {
            mods.push("Alt");
        }
        if active(xkb::MOD_NAME_SHIFT) {
            mods.push("Shift");
        }
        if active(xkb::MOD_NAME_ISO_LEVEL3_SHIFT) {
            mods.push("Mod5");
        }
        Some(format_combo(&mods, &trigger_name(&name)))
    }

    /// Whether a key is held (the loop must keep waking for repeats).
    pub fn repeating(&self) -> bool {
        self.held.is_some()
    }

    /// Repeats that are due now (several if the loop was late).
    pub fn due(&mut self, now: Instant) -> Vec<Key> {
        let mut out = Vec::new();
        let Some((key, mut next)) = self.held else { return out };
        let every = Duration::from_secs_f64(1.0 / self.rate.max(1) as f64);
        while next <= now && out.len() < 8 {
            if let Some(k) = self.translate(key) {
                out.push(k);
            }
            next += every;
        }
        self.held = Some((key, next));
        out
    }

    fn translate(&self, key: u32) -> Option<Key> {
        use xkb::keysyms as ks;
        let s = self.state.as_ref()?;
        let code = xkb::Keycode::new(key + 8);
        let sym = s.key_get_one_sym(code).raw();
        let ctrl = s.mod_name_is_active(xkb::MOD_NAME_CTRL, xkb::STATE_MODS_EFFECTIVE);
        let shift = s.mod_name_is_active(xkb::MOD_NAME_SHIFT, xkb::STATE_MODS_EFFECTIVE);
        Some(match sym {
            ks::KEY_Return | ks::KEY_KP_Enter => Key::Enter,
            ks::KEY_Escape => Key::Escape,
            ks::KEY_BackSpace if ctrl => Key::BackWord,
            ks::KEY_BackSpace => Key::Backspace,
            ks::KEY_Delete | ks::KEY_KP_Delete => Key::Delete,
            ks::KEY_Left | ks::KEY_KP_Left => Key::Left,
            ks::KEY_Right | ks::KEY_KP_Right => Key::Right,
            ks::KEY_Up | ks::KEY_KP_Up => Key::Up,
            ks::KEY_Down | ks::KEY_KP_Down => Key::Down,
            ks::KEY_Home | ks::KEY_KP_Home => Key::Home,
            ks::KEY_End | ks::KEY_KP_End => Key::End,
            ks::KEY_Page_Up | ks::KEY_KP_Page_Up => Key::PageUp,
            ks::KEY_Page_Down | ks::KEY_KP_Page_Down => Key::PageDown,
            ks::KEY_ISO_Left_Tab => Key::BackTab,
            ks::KEY_Tab if shift => Key::BackTab,
            ks::KEY_Tab => Key::Tab,
            // Emacs/readline-style editing and vim-ish list movement.
            ks::KEY_w if ctrl => Key::BackWord,
            ks::KEY_d | ks::KEY_D if ctrl && shift => Key::Shelve,
            ks::KEY_d if ctrl => Key::Pin,
            ks::KEY_u if ctrl => Key::BackAll,
            ks::KEY_z | ks::KEY_Z if ctrl && shift => Key::Redo,
            ks::KEY_y if ctrl => Key::Redo,
            ks::KEY_z if ctrl => Key::Undo,
            ks::KEY_h if ctrl => Key::Backspace,
            ks::KEY_n | ks::KEY_j if ctrl => Key::Down,
            ks::KEY_p | ks::KEY_k if ctrl => Key::Up,
            ks::KEY_a if ctrl => Key::Home,
            ks::KEY_e if ctrl => Key::End,
            _ if ctrl => return None,
            _ => {
                let text = s.key_get_utf8(code);
                if text.is_empty() || text.chars().any(char::is_control) {
                    return None;
                }
                Key::Text(text)
            }
        })
    }
}

/// Whether a keysym is a modifier key (not a bind trigger on its own).
fn is_modifier_sym(sym: xkb::Keysym) -> bool {
    use xkb::keysyms as ks;
    matches!(
        sym.raw(),
        ks::KEY_Shift_L | ks::KEY_Shift_R
            | ks::KEY_Control_L | ks::KEY_Control_R
            | ks::KEY_Alt_L | ks::KEY_Alt_R
            | ks::KEY_Super_L | ks::KEY_Super_R
            | ks::KEY_Meta_L | ks::KEY_Meta_R
            | ks::KEY_Hyper_L | ks::KEY_Hyper_R
            | ks::KEY_ISO_Level3_Shift | ks::KEY_ISO_Level5_Shift
            | ks::KEY_Caps_Lock | ks::KEY_Num_Lock
    )
}

/// Canonical trigger spelling: single ASCII letters upper-cased (`q` → `Q`),
/// named keys kept as xkb reports them (`Return`, `XF86AudioPlay`, `less`).
fn trigger_name(name: &str) -> String {
    if name.len() == 1 && name.is_ascii() {
        name.to_ascii_uppercase()
    } else {
        name.to_string()
    }
}

/// Join modifiers and a trigger into a niri combo (`Mod+Shift+Q`).
fn format_combo(mods: &[&str], trigger: &str) -> String {
    if mods.is_empty() {
        trigger.to_string()
    } else {
        format!("{}+{}", mods.join("+"), trigger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combo_formatting_and_trigger_case() {
        assert_eq!(format_combo(&[], "Q"), "Q");
        assert_eq!(format_combo(&["Mod"], "Q"), "Mod+Q");
        assert_eq!(format_combo(&["Mod", "Shift"], "Q"), "Mod+Shift+Q");
        assert_eq!(trigger_name("q"), "Q");
        assert_eq!(trigger_name("Q"), "Q");
        assert_eq!(trigger_name("Return"), "Return");
        assert_eq!(trigger_name("XF86AudioPlay"), "XF86AudioPlay");
        assert_eq!(trigger_name("less"), "less");
    }

    #[test]
    fn modifier_keys_are_not_triggers() {
        use xkb::keysyms as ks;
        assert!(is_modifier_sym(xkb::Keysym::new(ks::KEY_Shift_L)));
        assert!(is_modifier_sym(xkb::Keysym::new(ks::KEY_Super_R)));
        assert!(is_modifier_sym(xkb::Keysym::new(ks::KEY_ISO_Level3_Shift)));
        assert!(!is_modifier_sym(xkb::Keysym::new(ks::KEY_q)));
        assert!(!is_modifier_sym(xkb::Keysym::new(ks::KEY_Return)));
    }

    #[test]
    fn bind_combo_from_a_us_keymap() {
        // A real keymap so the keysym/modifier path is exercised end to end.
        let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let Some(km) = xkb::Keymap::new_from_names(&ctx, "evdev", "pc", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS) else { return };
        let mut kb = Keyboard { keymap: Some(km.clone()), state: Some(xkb::State::new(&km)), ..Default::default() };
        // evdev keycode for 'q' is 16 (xkb keycode 24); press with no mods.
        let q_evdev = 16;
        assert_eq!(kb.bind_combo(q_evdev).as_deref(), Some("Q"));
        // Depress Super (Mod4) and press 'q' again.
        let idx = km.mod_get_index(xkb::MOD_NAME_LOGO);
        kb.set_modifiers(1u32 << idx, 0, 0, 0);
        assert_eq!(kb.bind_combo(q_evdev).as_deref(), Some("Mod+Q"));
        kb.set_modifiers(0, 0, 0, 0);
        // A pure modifier key (left Super, evdev 125) is not a trigger.
        assert_eq!(kb.bind_combo(125), None);
    }
}
