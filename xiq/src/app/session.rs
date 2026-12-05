//! Which logind session is ours, and whether its sleep and lock are ours to
//! watch at all. Pure: what is asked of logind is behind [`Logind`].

use std::ffi::OsStr;

/// The three ways logind can name a session; each `None` where it has none.
pub trait Logind {
    /// `GetSessionByPID`: the session a process belongs to.
    fn by_pid(&self, pid: u32) -> Option<String>;
    /// `GetSession`.
    fn by_id(&self, id: &str) -> Option<String>;
    /// The `Display` session of a user: its graphical one.
    fn display(&self, uid: u32) -> Option<String>;
}

/// The path of our session: the one our process is in, else the one
/// `XDG_SESSION_ID` names, else the user's graphical one. A xiq started
/// outside the session, as a user unit or a terminal's own scope, is in none.
pub fn find(logind: &impl Logind, pid: u32, named: Option<&str>, uid: u32) -> Option<String> {
    logind
        .by_pid(pid)
        .or_else(|| named.filter(|id| !id.is_empty()).and_then(|id| logind.by_id(id)))
        .or_else(|| logind.display(uid))
}

/// A `Display` property: no session is an empty id.
pub fn display_path(id: &str, path: &str) -> Option<String> {
    (!id.is_empty() && path != "/").then(|| path.to_string())
}

/// Whether to watch logind. Nested (`XIC_NESTED`, which xic sets for what it
/// starts) the host's session sleeps and locks, and its locker sees to it.
/// `ours` is asked only otherwise.
pub fn wanted(nested: Option<&OsStr>, ours: impl FnOnce() -> bool) -> bool {
    nested.is_none() && ours()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// logind as told: what each way answers.
    #[derive(Default)]
    struct Fake {
        pid: Option<&'static str>,
        id: Option<(&'static str, &'static str)>,
        display: Option<&'static str>,
    }

    impl Logind for Fake {
        fn by_pid(&self, _: u32) -> Option<String> {
            self.pid.map(String::from)
        }
        fn by_id(&self, id: &str) -> Option<String> {
            self.id.filter(|known| known.0 == id).map(|known| known.1.to_string())
        }
        fn display(&self, _: u32) -> Option<String> {
            self.display.map(String::from)
        }
    }

    #[test]
    fn the_session_of_our_process_comes_first() {
        let all = Fake { pid: Some("/pid"), id: Some(("3", "/id")), display: Some("/display") };
        assert_eq!(find(&all, 1, Some("3"), 1000).as_deref(), Some("/pid"));
    }

    #[test]
    fn outside_a_session_the_named_one_then_the_users_graphical_one() {
        let outside = Fake { pid: None, id: Some(("3", "/id")), display: Some("/display") };
        assert_eq!(find(&outside, 1, Some("3"), 1000).as_deref(), Some("/id"));
        // Not named, empty, or one that is gone.
        for named in [None, Some(""), Some("9")] {
            assert_eq!(find(&outside, 1, named, 1000).as_deref(), Some("/display"), "{named:?}");
        }
    }

    #[test]
    fn with_no_session_anywhere_there_is_none() {
        assert_eq!(find(&Fake::default(), 1, Some("3"), 1000), None);
        assert_eq!(display_path("", "/"), None);
        assert_eq!(display_path("3", "/org/freedesktop/login1/session/_33").as_deref(), Some("/org/freedesktop/login1/session/_33"));
    }

    #[test]
    fn nested_the_hooks_are_not_started_and_nothing_is_asked() {
        assert!(!wanted(Some(OsStr::new("1")), || panic!("asked")));
        assert!(wanted(None, || true));
        assert!(!wanted(None, || false));
    }
}
