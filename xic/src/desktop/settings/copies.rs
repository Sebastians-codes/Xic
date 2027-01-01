//! The settings of what is kept of what one copies.

use super::{Change, Key, on_off, switch};
use crate::copying::{Lasts, Settings, Tune};
use crate::desktop::Desktop;

const MOST: std::ops::RangeInclusive<u32> = 10..=crate::config::COPIES_MOST;
const MOST_PROGRAMS: usize = 32;
const LONGEST_PROGRAM: usize = 128;

pub(super) const KEYS: [Key; 4] = [
    Key {
        name: "copies",
        shape: "choice off on",
        takes: "on (what is copied is kept, to be copied again) or off, which forgets all of it",
        read: |v| switch(v).map(Tune::On).map(Change::Copies),
        show: |now| on_off(now.copies.on),
    },
    Key {
        name: "copies-last",
        shape: "choice 10min 1h 8h 1d session",
        takes: "10min, 1h, 8h, 1d or session: then a copy is forgotten, on the clipboard too",
        read: |v| Lasts::parse(v).map(Tune::Lasts).map(Change::Copies),
        show: |now| now.copies.lasts.word().to_owned(),
    },
    Key {
        name: "copies-most",
        shape: "number 10 500 10",
        takes: "10 to 500: the oldest goes for one more",
        read: |v| {
            let most = v.parse().ok().filter(|n| MOST.contains(n));
            most.map(Tune::Most).map(Change::Copies)
        },
        show: |now| now.copies.most.to_string(),
    },
    Key {
        name: "copies-except",
        shape: "text",
        takes: "none, or programs of which no copy is kept, by app id or its end, as Bitwarden,KeePassXC",
        read: |v| programs(v).map(Tune::Except).map(Change::Copies),
        show: |now| match now.copies.except.is_empty() {
            true => "none".into(),
            false => now.copies.except.join(","),
        },
    },
];

impl Desktop {
    /// What is to be kept of what is copied.
    pub fn copying(&self) -> &Settings {
        &self.copying
    }
}

/// One not installed is as good: it may be later.
fn programs(value: &str) -> Option<Vec<String>> {
    if value == "none" {
        return Some(Vec::new());
    }
    let plain = |p: &str| p.chars().all(|c| !c.is_control());
    let fits = |p: &str| (1..=LONGEST_PROGRAM).contains(&p.len()) && plain(p);
    let all: Vec<&str> = value.split(',').map(str::trim).collect();
    let good = all.len() <= MOST_PROGRAMS && all.iter().all(|p| fits(p));
    good.then(|| all.into_iter().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;
    use crate::desktop::Options;

    #[test]
    fn accepts_what_can_be_kept_and_shows_it_as_it_was_said() {
        let mut desktop = Desktop::new(Options::default());
        let listed = desktop.settings();
        for line in [
            "\ncopies on  ",
            "\ncopies-last session  ",
            "\ncopies-most 500  ",
            "\ncopies-except none  ",
        ] {
            assert!(listed.contains(line), "{listed}");
        }
        for (name, value) in [
            ("copies", "off"),
            ("copies-last", "10min"),
            ("copies-most", "10"),
            ("copies-except", "Bitwarden,org.keepassxc.KeePassXC"),
        ] {
            desktop.change(read(name, value).unwrap());
            let listed = desktop.settings();
            assert!(listed.contains(&format!("\n{name} {value}  ")), "{listed}");
        }
        let spaced = read("copies-except", "a b, c").unwrap();
        let apart = vec!["a b".to_owned(), "c".to_owned()];
        assert_eq!(spaced, Change::Copies(Tune::Except(apart)));
    }

    #[test]
    fn rejects_what_makes_no_sense() {
        for (name, value) in [
            ("copies", "1"),
            ("copies-last", "2h"),
            ("copies-most", "9"),
            ("copies-most", "501"),
            ("copies-except", ""),
            ("copies-except", "a,,b"),
            ("copies-except", "a\nb"),
        ] {
            assert!(read(name, value).is_err(), "{name} {value:?}");
        }
    }
}
