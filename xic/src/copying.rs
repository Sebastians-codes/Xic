//! What is to be kept of what one copies: whether anything is, how much, for
//! how long, and from which programs nothing. Pure; the keeper
//! (`backend/copies`) goes by it, and the server hides from that what the
//! programs named here copy.

/// How long a copy is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lasts {
    TenMinutes,
    Hour,
    EightHours,
    Day,
    Session,
}

impl Lasts {
    pub const ALL: [Lasts; 5] = [
        Lasts::TenMinutes,
        Lasts::Hour,
        Lasts::EightHours,
        Lasts::Day,
        Lasts::Session,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Lasts::TenMinutes => "10min",
            Lasts::Hour => "1h",
            Lasts::EightHours => "8h",
            Lasts::Day => "1d",
            Lasts::Session => "session",
        }
    }

    pub fn parse(word: &str) -> Option<Lasts> {
        Lasts::ALL.into_iter().find(|l| l.word() == word)
    }

    /// None for as long as the session goes on.
    const fn seconds(self) -> u32 {
        match self {
            Lasts::TenMinutes => 600,
            Lasts::Hour => 3600,
            Lasts::EightHours => 8 * 3600,
            Lasts::Day => 24 * 3600,
            Lasts::Session => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub on: bool,
    pub lasts: Lasts,
    pub most: u32,
    /// Programs by their app ids, or the last part of those.
    pub except: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tune {
    On(bool),
    Lasts(Lasts),
    Most(u32),
    Except(Vec<String>),
}

/// What the keeper has to know of it: none at all is kept of a `most` of 0,
/// and `seconds` of 0 is for the whole session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub most: u32,
    pub seconds: u32,
}

impl Settings {
    pub const DEFAULT: Settings = Settings {
        on: true,
        lasts: Lasts::Session,
        most: crate::config::COPIES_MOST,
        except: Vec::new(),
    };

    pub fn tune(&mut self, tune: Tune) {
        match tune {
            Tune::On(on) => self.on = on,
            Tune::Lasts(lasts) => self.lasts = lasts,
            Tune::Most(most) => self.most = most,
            Tune::Except(programs) => self.except = programs,
        }
    }

    pub fn rules(&self) -> Rules {
        Rules {
            most: if self.on { self.most } else { 0 },
            seconds: self.lasts.seconds(),
        }
    }

    /// Whether what this program copies is not to be kept. People know
    /// `org.keepassxc.KeePassXC` as KeePassXC.
    pub fn excepts(&self, app_id: &str) -> bool {
        let name = app_id.rsplit('.').next().unwrap_or(app_id);
        let named = |e: &String| e.eq_ignore_ascii_case(app_id) || e.eq_ignore_ascii_case(name);
        !app_id.is_empty() && self.except.iter().any(named)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_follows_the_settings() {
        let mut set = Settings::default();
        let most = crate::config::COPIES_MOST;
        assert_eq!(set.rules(), Rules { most, seconds: 0 });
        set.tune(Tune::Most(50));
        set.tune(Tune::Lasts(Lasts::Hour));
        let hour = Rules {
            most: 50,
            seconds: 3600,
        };
        assert_eq!(set.rules(), hour);
        set.tune(Tune::On(false));
        assert_eq!(set.rules().most, 0);
        set.tune(Tune::On(true));
        assert_eq!(set.rules(), hour, "the rest is as it was set");
    }

    #[test]
    fn a_program_is_known_by_its_app_id_or_the_end_of_it() {
        let mut set = Settings::default();
        assert!(!set.excepts("org.keepassxc.KeePassXC") && !set.excepts(""));
        set.tune(Tune::Except(vec![
            "keepassxc".into(),
            "Com.Example.App".into(),
        ]));
        for app in ["org.keepassxc.KeePassXC", "KeePassXC", "com.example.app"] {
            assert!(set.excepts(app), "{app}");
        }
        for app in ["org.keepassxc.Helper", "app", "other.App", ""] {
            assert!(!set.excepts(app), "{app}");
        }
    }
}
