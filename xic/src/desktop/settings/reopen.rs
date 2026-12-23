//! Whether windows are opened again after a restart (`event_loop/reopen.rs`).

use super::{Change, Key, on_off, switch};

pub(super) const KEYS: [Key; 1] = [Key {
    name: "reopen",
    shape: "choice off on",
    takes: "on or off: whether windows are opened again after a restart",
    read: |v| switch(v).map(Change::Reopen),
    show: |now| on_off(now.reopens),
}];

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;

    #[test]
    fn accepts_on_and_off() {
        assert_eq!(read("reopen", "on"), Ok(Change::Reopen(true)));
        assert_eq!(read("reopen", "off"), Ok(Change::Reopen(false)));
    }

    #[test]
    fn rejects_anything_else() {
        for value in ["", "skip", "On"] {
            assert!(read("reopen", value).is_err(), "{value:?}");
        }
    }
}
