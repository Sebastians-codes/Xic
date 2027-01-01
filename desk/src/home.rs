//! Which monitor a program is on. Nobody tells that to a program in a terminal, but xic lists its
//! windows with the monitor each is on and the process it is of (`xic windows`): one of them is
//! the terminal's.

use std::path::Path;

use crate::xic::quoted;

/// More that started each other than that is a loop.
const DEEPEST: usize = 32;

/// By what a program knows the window it is in.
#[derive(Clone, Debug, Default)]
pub struct Home {
    /// What the window is called while the program is open.
    pub title: &'static str,
    /// This process and those it was started by, the nearest first.
    pub line: Vec<u32>,
    /// What hyq calls itself, if it runs in one: its window is of another process than the one
    /// that runs what is in it, and is titled with that name at the end, whatever is in front.
    pub session: Option<String>,
}

/// An open window, as xic tells of it.
struct Window<'a> {
    title: String,
    monitor: Option<&'a str>,
    process: Option<u32>,
    /// What xiq calls it by.
    number: Option<u32>,
    x11: bool,
    app: String,
}

/// A window of a program, or the one it runs in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Open {
    pub title: String,
    pub monitor: Option<String>,
    /// What xiq calls it by; none where xic is too old to say it.
    pub number: Option<u32>,
    /// It is another program's, and this one runs in there.
    pub within: bool,
}

/// The windows of a program called `name` that runs as `pids`, the one that began first at the
/// front, by what xic `said` of them all. One without any has that in which it runs.
pub fn windows(root: &Path, pids: &[i32], name: &str, said: &str) -> Vec<Open> {
    let all: Vec<Window<'_>> = said.lines().filter_map(window).collect();
    let open = |within: bool, fits: &dyn Fn(&Window<'_>) -> bool| {
        let found = all.iter().filter(|window| fits(window)).map(|window| Open {
            title: window.title.clone(),
            monitor: window.monitor.map(str::to_owned),
            number: window.number,
            within,
        });
        Some(found.collect::<Vec<_>>()).filter(|found| !found.is_empty())
    };
    let of = |process: u32| move |window: &Window<'_>| window.process == Some(process);
    let own = |window: &Window<'_>| {
        pids.iter().any(|pid| u32::try_from(*pid).is_ok_and(|pid| of(pid)(window)))
    };
    // those of X11 are all of one process, which shows them for the others
    let called = |window: &Window<'_>| {
        let last = window.app.rsplit('.').next().unwrap_or_default();
        window.x11 && (window.app.eq_ignore_ascii_case(name) || last.eq_ignore_ascii_case(name))
    };
    let around = || {
        let first = u32::try_from(*pids.first()?).ok()?;
        let set = std::fs::read(root.join(first.to_string()).join("environ")).unwrap_or_default();
        let set = String::from_utf8_lossy(&set);
        let variable = |name: &str| {
            let all = set.split('\0').filter_map(|set| set.split_once('='));
            all.into_iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_owned())
        };
        let Home { line, session, .. } = Home::of(root, first, "", variable);
        let started = line.iter().skip(1).find_map(|process| open(true, &of(*process)));
        started.or_else(|| {
            let session = session?;
            open(true, &|window| ends_with(&window.title, &session))
        })
    };
    open(false, &own).or_else(|| open(false, &called)).or_else(around).unwrap_or_default()
}

/// Whether a window is titled with the name of that hyq at the end.
fn ends_with(title: &str, session: &str) -> bool {
    let before = title.strip_suffix(session);
    before.is_some_and(|before| before.is_empty() || before.ends_with("· "))
}

impl Home {
    /// That of the process `own`, whose window is called `title`, by the `/proc` at `root` and what `variable` answers for the
    /// environment.
    pub fn of(
        root: &Path,
        own: u32,
        title: &'static str,
        variable: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let parent = |process: &u32| parent(root, *process).filter(|parent| *parent > 1);
        let line = std::iter::successors(Some(own), parent).take(DEEPEST).collect();
        Self { title, line, session: variable("HYQ").filter(|name| !name.is_empty()) }
    }

    /// The monitor its window is on, by what xic `said` of them all. Where several may be it, it
    /// is the one on `last`, if one is there.
    pub fn monitor(&self, said: &str, last: Option<&str>) -> Option<String> {
        let all: Vec<Window<'_>> = said.lines().filter_map(window).collect();
        let pick = |fits: &dyn Fn(&Window<'_>) -> bool| {
            let found: Vec<_> = all.iter().filter(|w| fits(w)).map(|w| w.monitor).collect();
            let stays = last.is_some() && found.contains(&last);
            if stays { Some(last) } else { found.first().copied() }
        };
        let named = |window: &Window<'_>| is_called(&window.title, self.title);
        // a terminal may be one process with many windows
        let started = self.line.iter().find_map(|process| {
            let of = |window: &Window<'_>| window.process == Some(*process);
            pick(&|window| of(window) && named(window)).or_else(|| pick(&of))
        });
        let session = || {
            let name = self.session.as_deref()?;
            pick(&|window| ends_with(&window.title, name))
        };
        started.or_else(session).or_else(|| pick(&named))?.map(str::to_owned)
    }
}

/// Whether a window is called so, perhaps with what its terminal adds.
fn is_called(title: &str, name: &str) -> bool {
    let more = title.strip_prefix(name).map(str::trim_start);
    !name.is_empty() && more.is_some_and(|more| !more.starts_with(char::is_alphanumeric))
}

/// The process that started another, or that took it over since.
fn parent(root: &Path, process: u32) -> Option<u32> {
    let stat = std::fs::read(root.join(process.to_string()).join("stat")).ok()?;
    // its name is in brackets and may have some of its own
    let stat = String::from_utf8_lossy(&stat);
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// `app_id "…"  title "…"`, then `on CONNECTOR`, `process N` and more, two spaces between them.
fn window(line: &str) -> Option<Window<'_>> {
    let (app, rest) = quoted(line.strip_prefix("app_id ")?)?;
    let (title, rest) = quoted(rest.trim_start().strip_prefix("title ")?)?;
    let said = |what: &str| rest.split("  ").find_map(|word| word.strip_prefix(what));
    let number = |what: &str| said(what).and_then(|number| number.parse().ok());
    let (process, number) = (number("process "), number("window "));
    let x11 = rest.split("  ").any(|word| word == "x11");
    Some(Window { title, monitor: said("on "), process, number, x11, app })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `/proc` of the test's own.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("desk-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            Self(at)
        }

        fn write(&self, name: &str, text: &str) {
            let at = self.0.join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn on(line: &[u32], session: Option<&str>, said: &str, last: Option<&str>) -> Option<String> {
        let session = session.map(str::to_owned);
        Home { title: "pulse", line: line.to_vec(), session }.monitor(said, last)
    }

    #[test]
    fn it_is_known_by_the_nearest_of_those_that_started_it() {
        let said = "app_id \"a\"  title \"~\"  on DP-1  process 5\n\
                    app_id \"b\"  title \"~\"  on DP-2  process 7  rules 3\n\
                    app_id \"c\"  title \"pulse\"  on DP-3  process 99\n";
        assert_eq!(on(&[9, 7, 5], None, said, None).as_deref(), Some("DP-2"));
        assert_eq!(on(&[9, 5], None, said, None).as_deref(), Some("DP-1"));
        // started by none of them, it goes by the title
        assert_eq!(on(&[9], None, said, None).as_deref(), Some("DP-3"));
    }

    #[test]
    fn of_one_process_s_windows_it_is_the_one_that_is_called_so() {
        let said = "app_id \"a\"  title \"vim\"  on DP-1  process 7\n\
                    app_id \"a\"  title \"pulse\"  on DP-2  process 7\n\
                    app_id \"a\"  title \"pulse\"  on DP-3  process 7\n";
        assert_eq!(on(&[9, 7], None, said, None).as_deref(), Some("DP-2"));
        // two are, and it was there: it stays
        assert_eq!(on(&[9, 7], None, said, Some("DP-3")).as_deref(), Some("DP-3"));
        assert_eq!(on(&[9, 7], None, said, Some("DP-1")).as_deref(), Some("DP-2"));
    }

    #[test]
    fn hyq_s_window_is_known_by_the_name_of_that_hyq() {
        let said = "app_id \"hyq\"  title \"pulse · hyq2\"  on DP-1  process 50\n\
                    app_id \"hyq\"  title \"vim \\\"x\\\"  on DP-9 · hyq\"  on DP-2  process 60\n";
        assert_eq!(on(&[9, 8], Some("hyq"), said, None).as_deref(), Some("DP-2"));
        assert_eq!(on(&[9, 8], Some("hyq2"), said, None).as_deref(), Some("DP-1"));
        // in none that is there, the title is left
        assert_eq!(on(&[9, 8], Some("hyq3"), said, None).as_deref(), Some("DP-1"));
    }

    #[test]
    fn a_title_that_only_begins_like_it_is_another_s() {
        for title in ["pulse", "pulse · hyq2", "pulse - Konsole", "pulse — foot"] {
            assert!(is_called(title, "pulse"), "{title}");
        }
        assert!(!is_called("", ""), "one without a name is none");
        for title in ["pulseaudio", "pulse audio settings", "my pulse", ""] {
            assert!(!is_called(title, "pulse"), "{title}");
        }
    }

    #[test]
    fn an_answer_without_monitors_or_with_none_of_its_windows_says_nothing() {
        let old = "app_id \"a\"  title \"pulse\"  rules 3\n";
        let others = "app_id \"a\"  title \"vim\"  on DP-1  process 5\nwhat is this\n";
        for said in ["", old, others] {
            assert_eq!(on(&[9, 7], None, said, Some("DP-1")), None, "{said}");
        }
    }

    #[test]
    fn a_program_has_its_own_windows_or_the_one_it_runs_in() {
        let folder = Folder::new("windows");
        for (pid, parent) in [(30, 20), (20, 10), (10, 1), (41, 40), (40, 1), (50, 1)] {
            let stat =
                format!("{pid} (x) S {parent} 1 1 0 -1 1 9 9 9 9 1 1 3 4 20 0 5 0 90 99 8 7");
            folder.write(&format!("{pid}/stat"), &stat);
        }
        folder.write("41/environ", "A=1\0HYQ=hyq2\0");
        let said = "app_id \"foot\"  title \"~\"  on DP-1  process 10  window 3\n\
                    app_id \"web\"  title \"one\"  on DP-2  process 50  window 4\n\
                    app_id \"web\"  title \"two\"  process 50  window 5\n\
                    app_id \"hyq\"  title \"vim · hyq2\"  on DP-1  process 77  window 6\n\
                    app_id \"steam\"  title \"Steam\"  on DP-1  process 78  window 7  x11\n";
        let found = |pids: &[i32], name: &str| {
            let found = windows(&folder.0, pids, name, said);
            found.iter().map(|open| (open.number.unwrap(), open.within)).collect::<Vec<_>>()
        };
        assert_eq!(found(&[50, 51], "web"), [(4, false), (5, false)]);
        assert_eq!(found(&[30], "cargo"), [(3, true)], "in a terminal");
        assert_eq!(found(&[41], "node"), [(6, true)], "in a hyq, whose window is another's");
        assert_eq!(found(&[99], "Steam"), [(7, false)], "X11 says no process");
        assert_eq!(found(&[99], "nobody"), []);
    }

    #[test]
    fn its_line_goes_up_to_the_first_process_and_no_further() {
        let folder = Folder::new("line");
        for (pid, parent) in [(9, 7), (7, 5), (5, 1), (1, 0)] {
            let stat = format!(
                "{pid} (a) b) S {parent} 1 1 0 -1 4194560 9 9 9 9 1 1 3 4 20 0 5 0 90 99 88 7"
            );
            folder.write(&format!("{pid}/stat"), &stat);
        }
        let home =
            Home::of(&folder.0, 9, "pulse", |name| (name == "HYQ").then(|| "hyq2".to_owned()));
        assert_eq!((&home.line[..], home.session.as_deref()), (&[9, 7, 5][..], Some("hyq2")));
        assert_eq!(Home::of(&folder.0, 4, "pulse", |_| Some(String::new())).session, None);
    }
}
