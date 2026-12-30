//! What the user has keys do instead of what `bindings` says: only what is
//! different, as text `Mod+X=close Mod+Q=none`. Pure.

use std::fmt;

use super::bindings::{self, Command, Held, named};
use super::shortcut::Shortcut;

/// No key does anything else; and of one key, that it does nothing: it is the
/// programs'.
const NONE: &str = "none";
/// The longest text of them all, which has to fit a message to the shell with
/// what is said of it.
const MOST_TEXT: usize = 3500;
/// The longest word said again to whoever wrote it.
const MOST_SAID: usize = 60;

#[derive(Clone, Debug, PartialEq)]
struct Bind {
    key: Shortcut,
    /// Nothing, if the user gave the key up.
    does: Option<Command>,
}

/// The keys the user changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binds(Vec<Bind>);

/// What the user changed about a key.
#[derive(Clone, Debug, PartialEq)]
pub enum Changed {
    Does(Command),
    /// It is no bind of xic's any more.
    GivenUp,
}

impl Binds {
    /// `Err` says what is wrong, of the first that is.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut all = Vec::new();
        if text.trim() == NONE {
            return Ok(Binds(all));
        }
        for word in text.split_whitespace() {
            let bind = read(word).map_err(|why| format!("{:?}: {why}", said(word)))?;
            if all.iter().any(|b: &Bind| b.key == bind.key) {
                return Err(format!("{} is there twice", bind.key));
            }
            all.push(bind);
        }
        if all.is_empty() {
            return Err(format!("{NONE} is for no changes"));
        }
        let all = Binds(all);
        match all.to_string().len() {
            ..=MOST_TEXT => Ok(all),
            _ => Err(format!("more than {MOST_TEXT} letters are too many")),
        }
    }

    /// What the user has a key do with these held, if they changed it.
    pub fn of(&self, code: u32, held: Held, alt_is_mod: bool) -> Option<Changed> {
        let find = |held| self.0.iter().find(|b| b.key.is(code, held));
        let bind = find(held).or_else(|| find(held.with_mod(alt_is_mod)))?;
        let does = bind.does.clone();
        Some(does.map_or(Changed::GivenUp, Changed::Does))
    }
}

fn read(word: &str) -> Result<Bind, String> {
    let (key, does) = word.split_once('=').ok_or("a key, = and what it does")?;
    let key = Shortcut::parse(key).ok_or("no key, or one that is needed for typing")?;
    if bindings::fixed(key.code, key.held).is_some() {
        return Err("the ways out of xic stay as they are".into());
    }
    let does = match does {
        NONE => None,
        named::SHELL => Some(Command::Shell(key)),
        name => Some(named::named(name).ok_or_else(|| {
            let names: Vec<_> = named::names().collect();
            let names = names.join(", ");
            format!("a key can do {NONE}, {}, {names}", named::SHELL)
        })?),
    };
    Ok(Bind { key, does })
}

fn said(word: &str) -> &str {
    let end = word
        .char_indices()
        .nth(MOST_SAID)
        .map_or(word.len(), |c| c.0);
    &word[..end]
}

impl fmt::Display for Binds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str(NONE);
        }
        for (at, Bind { key, does }) in self.0.iter().enumerate() {
            let apart = if at == 0 { "" } else { " " };
            let does = does.as_ref().map_or(NONE, named::name);
            write!(f, "{apart}{key}={does}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use layout::Action;

    use super::super::bindings::key;
    use super::*;

    const MOD: Held = Held {
        shift: false,
        ctrl: false,
        alt: false,
        logo: true,
    };

    fn binds(text: &str) -> Binds {
        Binds::parse(text).unwrap()
    }

    #[test]
    fn accepts_keys_with_what_they_do_and_writes_them_the_same() {
        for text in [
            "none",
            "Mod+X=close Mod+Q=none",
            "Mod+Ctrl+Alt+Shift+F5=workspace-10",
            "Print=none Shift+Print=screenshot",
            "VolumeUp=next-song Ctrl+Alt+T=shell",
        ] {
            assert_eq!(binds(text).to_string(), text);
        }
        assert_eq!(binds(" super+x=close "), binds("Mod+X=close"));
    }

    #[test]
    fn rejects_what_is_no_key_nothing_to_do_or_a_way_out_and_says_which() {
        for (text, says) in [
            ("", "none is for no changes"),
            ("Mod+X", "\"Mod+X\": a key, = and"),
            ("X=close", "\"X=close\": no key"),
            ("Shift+X=close", "typing"),
            ("Esc=close", "typing"),
            ("Mod+Hyper=close", "no key"),
            (
                "Mod+X=closed",
                "\"Mod+X=closed\": a key can do none, shell, ",
            ),
            ("Mod+X=close none", "\"none\": a key"),
            ("Mod+X=close Super+x=none", "Mod+X is there twice"),
            ("Ctrl+Alt+Backspace=none", "stay as they are"),
            ("Mod+Ctrl+Alt+Backspace=close", "stay as they are"),
            ("Ctrl+Alt+F2=close", "stay as they are"),
        ] {
            let why = Binds::parse(text).unwrap_err();
            assert!(why.contains(says), "{text:?}: {why}");
        }
        let long = format!("Mod+X={}", "ö".repeat(4000));
        assert!(Binds::parse(&long).unwrap_err().len() < 2000);
    }

    #[test]
    fn rejects_more_than_fit_a_message() {
        let held = ["Mod", "Ctrl", "Alt", "Mod+Ctrl", "Mod+Alt", "Mod+Shift"];
        let keys = ('A'..='Z').chain('0'..='9');
        let all = keys.flat_map(|k| held.map(|h| format!("{h}+{k}=move-to-workspace-10")));
        let all: Vec<String> = all.collect();
        assert!(Binds::parse(&all[..90].join(" ")).is_ok());
        let why = Binds::parse(&all.join(" ")).unwrap_err();
        assert!(why.contains("too many"), "{why}");
    }

    #[test]
    fn a_key_is_changed_with_just_what_is_held() {
        let binds = binds("Mod+X=close Mod+Q=none");
        let close = Changed::Does(Command::Layout(Action::CloseFocused));
        let x = 45;
        assert_eq!(binds.of(x, MOD, false), Some(close.clone()));
        assert_eq!(binds.of(key::Q, MOD, false), Some(Changed::GivenUp));
        let more = Held { shift: true, ..MOD };
        assert_eq!(binds.of(x, more, false), None);
        assert_eq!(binds.of(x, Held::default(), false), None);
        // Alt is Mod where that was asked for alone.
        let alt = Held {
            alt: true,
            ..Held::default()
        };
        assert_eq!(binds.of(x, alt, true), Some(close));
        assert_eq!(binds.of(x, alt, false), None);
    }
}
