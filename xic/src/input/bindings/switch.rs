//! Alt+Tab's keys: those that start choosing among the windows, and those
//! that mean something only while one is choosing.

use super::{Held, key};

/// What the keys ask of the window switcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    /// Choose the next window, or with `back` the one before; `same_app`
    /// among the focused app's only.
    Step { back: bool, same_app: bool },
    /// Go nowhere after all.
    Stay,
    /// Ask the chosen window to close.
    Close,
}

/// Alt and nothing but Shift with it: not Super, which makes a `Mod` bind of
/// it, nor Ctrl.
fn alt(held: Held) -> bool {
    held.alt && !held.ctrl && !held.logo
}

/// Alt+Tab and Alt+` (the key above Tab), back with Shift.
pub(super) fn starting(code: u32, held: Held) -> Option<Switch> {
    let same_app = match code {
        key::TAB => false,
        key::GRAVE => true,
        _ => return None,
    };
    let back = held.shift;
    alt(held).then_some(Switch::Step { back, same_app })
}

/// The keys of a choice under way, while Alt is still held.
pub fn switching(code: u32, held: Held) -> Option<Switch> {
    let step = |back| {
        Some(Switch::Step {
            back,
            same_app: false,
        })
    };
    match code {
        _ if !alt(held) => None,
        key::LEFT | key::H => step(true),
        key::RIGHT | key::L => step(false),
        key::ESC => Some(Switch::Stay),
        key::Q => Some(Switch::Close),
        _ => starting(code, held),
    }
}
