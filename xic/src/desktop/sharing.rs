//! A program is to be given something to share: the user picks a screen or a
//! window on the panel the recorder has too (`picking/`), or nothing.

use layout::WindowId;

use super::Desktop;
use super::picking::Purpose;

/// What a program asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Tells this question from others.
    pub key: u64,
    /// Whether it takes screens, and windows.
    pub screens: bool,
    pub windows: bool,
    /// The app id of who asks, if known.
    pub app: String,
}

/// What the user picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    Monitor(u32),
    Window(WindowId),
}

impl Desktop {
    /// Asks the user, who must not be picking anything else: answered by
    /// [`Desktop::take_shared`], at once if there is no monitor to ask on.
    pub fn ask_to_share(&mut self, wanted: Wanted) {
        let key = wanted.key;
        self.open_picker(Purpose::Share(wanted));
        if self.share_asked() != Some(key) {
            self.answer_share(key, None);
        }
    }

    /// The key of the question the user is asked now.
    pub fn share_asked(&self) -> Option<u64> {
        match self.picking.purpose()? {
            Purpose::Share(wanted) => Some(wanted.key),
            _ => None,
        }
    }

    /// The answer to a question, by its key; with `None`, to share nothing.
    pub fn take_shared(&mut self) -> Option<(u64, Option<Shared>)> {
        self.shared.pop()
    }

    pub(super) fn answer_share(&mut self, key: u64, shared: Option<Shared>) {
        self.shared.push((key, shared));
    }
}
