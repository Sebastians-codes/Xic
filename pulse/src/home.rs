//! Which monitor pulse is on. Nobody tells that to a program in a terminal, but xic lists its
//! windows with the monitor each is on and the process it is of (`xic windows`): one of them is
//! the terminal's.

use std::path::Path;

use crate::read;
use crate::xic::quoted;

/// What the window is called while pulse is open.
const TITLE: &str = "pulse";
/// More that started each other than that is a loop.
const DEEPEST: usize = 32;

/// By what pulse knows the window it is in.
#[derive(Clone, Debug, Default)]
pub struct Home {
    /// This process and those it was started by, the nearest first.
    pub line: Vec<u32>,
    /// What hyq calls itself, if pulse runs in one: its window is of another process than the one
    /// that runs what is in it, and is titled with that name at the end, whatever is in front.
    pub session: Option<String>,
}

/// An open window, as xic tells of it.
struct Window<'a> {
    title: String,
    monitor: Option<&'a str>,
    process: Option<u32>,
}

impl Home {
    /// That of the process `own`, by the `/proc` at `root` and what `variable` answers for the
    /// environment.
    pub fn of(root: &Path, own: u32, variable: impl Fn(&str) -> Option<String>) -> Self {
        let parent = |process: &u32| read::parent(root, *process).filter(|parent| *parent > 1);
        let line = std::iter::successors(Some(own), parent).take(DEEPEST).collect();
        Self { line, session: variable("HYQ").filter(|name| !name.is_empty()) }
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
        let named = |window: &Window<'_>| is_pulse(&window.title);
        // a terminal may be one process with many windows
        let started = self.line.iter().find_map(|process| {
            let of = |window: &Window<'_>| window.process == Some(*process);
            pick(&|window| of(window) && named(window)).or_else(|| pick(&of))
        });
        let session = || {
            let name = self.session.as_deref()?;
            pick(&|window| {
                let before = window.title.strip_suffix(name);
                before.is_some_and(|before| before.is_empty() || before.ends_with("· "))
            })
        };
        started.or_else(session).or_else(|| pick(&named))?.map(str::to_owned)
    }
}

/// Whether a window is called so, perhaps with what its terminal adds.
fn is_pulse(title: &str) -> bool {
    let more = title.strip_prefix(TITLE).map(str::trim_start);
    more.is_some_and(|more| !more.starts_with(char::is_alphanumeric))
}

/// `app_id "…"  title "…"`, then `on CONNECTOR`, `process N` and more, two spaces between them.
fn window(line: &str) -> Option<Window<'_>> {
    let (_, rest) = quoted(line.strip_prefix("app_id ")?)?;
    let (title, rest) = quoted(rest.trim_start().strip_prefix("title ")?)?;
    let said = |what: &str| rest.split("  ").find_map(|word| word.strip_prefix(what));
    let process = said("process ").and_then(|process| process.parse().ok());
    Some(Window { title, monitor: said("on "), process })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::tests::Folder;

    fn on(line: &[u32], session: Option<&str>, said: &str, last: Option<&str>) -> Option<String> {
        let session = session.map(str::to_owned);
        Home { line: line.to_vec(), session }.monitor(said, last)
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
            assert!(is_pulse(title), "{title}");
        }
        for title in ["pulseaudio", "pulse audio settings", "my pulse", ""] {
            assert!(!is_pulse(title), "{title}");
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
    fn its_line_goes_up_to_the_first_process_and_no_further() {
        let folder = Folder::new("line");
        for (pid, parent) in [(9, 7), (7, 5), (5, 1), (1, 0)] {
            let stat = format!(
                "{pid} (a) b) S {parent} 1 1 0 -1 4194560 9 9 9 9 1 1 3 4 20 0 5 0 90 99 88 7"
            );
            folder.write(&format!("{pid}/stat"), &stat);
        }
        let home = Home::of(&folder.0, 9, |name| (name == "HYQ").then(|| "hyq2".to_owned()));
        assert_eq!((&home.line[..], home.session.as_deref()), (&[9, 7, 5][..], Some("hyq2")));
        assert_eq!(Home::of(&folder.0, 4, |_| Some(String::new())).session, None);
    }
}
