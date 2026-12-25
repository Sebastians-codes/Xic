//! The keys that are the shell's own (`desktop/shell_keys.rs`).

use super::{Change, Key};
use crate::input::shortcut::Shortcut;

/// More than a keyboard has to spare.
const MOST: usize = 64;
const NONE: &str = "none";

pub(super) const KEYS: [Key; 1] = [Key {
    name: "shell-keys",
    shape: "text",
    takes: "none, or up to 64 free keys, as \"Num1 Alt+F10\": the shell is told of them",
    read: |v| keys(v).map(Change::ShellKeys),
    show: |now| match now.shell_keys {
        [] => NONE.to_owned(),
        all => all
            .iter()
            .map(Shortcut::to_string)
            .collect::<Vec<_>>()
            .join(" "),
    },
}];

fn keys(text: &str) -> Option<Vec<Shortcut>> {
    if text == NONE {
        return Some(Vec::new());
    }
    let all: Vec<_> = text
        .split_whitespace()
        .map(Shortcut::parse)
        .collect::<Option<_>>()?;
    (1..=MOST).contains(&all.len()).then_some(all)
}

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;

    #[test]
    fn accepts_none_and_several_free_keys() {
        assert_eq!(read("shell-keys", "none"), Ok(Change::ShellKeys(vec![])));
        let both = ["Num1", "Alt+F10"].map(|k| Shortcut::parse(k).unwrap());
        let read = read("shell-keys", "num1  alt+f10");
        assert_eq!(read, Ok(Change::ShellKeys(both.to_vec())));
    }

    #[test]
    fn rejects_all_of_them_for_one_that_cannot_be() {
        let many = "F9 ".repeat(MOST + 1);
        // P writes, Mod+P pins.
        for value in ["", " ", "Num1 P", "Num1 Mod+P", "Num1 none", &many] {
            assert!(read("shell-keys", value).is_err(), "{value:?}");
        }
    }
}
