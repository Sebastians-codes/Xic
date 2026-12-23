//! What is to be started for the windows remembered, and in which order.

use layout::Stand;

use super::entries::{self, Entry};
use super::{Session, Window};

/// What to do at the start.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    /// As remembered, but only with the windows something is started for;
    /// each one's `process` is the start it comes by.
    pub session: Session,
    /// The commands, by that number, the ones to be started first ahead.
    pub starts: Vec<Vec<String>>,
}

/// Plans the starts for `session`: by the app's desktop entry, or for one
/// with none by its program if that ran with no arguments and `there` says
/// it still exists.
///
/// The windows of one process come by one start, as an app that had several
/// opens them itself. A terminal does not, so each of its windows gets one.
pub fn plan(mut session: Session, entries: &[Entry], there: impl Fn(&str) -> bool) -> Plan {
    let mut order: Vec<usize> = (0..session.windows.len()).collect();
    order.sort_by_key(|&at| rank(&session, &session.windows[at]));
    let mut starts: Vec<Vec<String>> = Vec::new();
    // The process each start is for; none may join a terminal's.
    let mut of: Vec<Option<u32>> = Vec::new();
    let mut comes_by = vec![None; session.windows.len()];
    for at in order {
        let window = &session.windows[at];
        let entry = entries::find(entries, &window.app);
        let argv = match entry {
            Some(entry) => entry.argv.clone(),
            None => match program(&session, window.process).filter(|p| there(p)) {
                Some(program) => vec![program.to_owned()],
                None => continue,
            },
        };
        let terminal = entry.is_some_and(|e| e.terminal);
        let mut made = starts.iter().zip(&of);
        let shared = made.position(|(a, p)| *p == Some(window.process) && *a == argv);
        let start = shared.filter(|_| !terminal).unwrap_or_else(|| {
            starts.push(argv);
            of.push((!terminal).then_some(window.process));
            starts.len() - 1
        });
        comes_by[at] = Some(start as u32);
    }
    let mut comes_by = comes_by.into_iter();
    session.windows.retain_mut(|window| {
        let start = comes_by.next().flatten();
        window.process = start.unwrap_or_default();
        start.is_some()
    });
    session.programs.clear();
    Plan { session, starts }
}

/// What the user will see first comes first.
fn rank(session: &Session, window: &Window) -> u8 {
    let on = &window.workspace;
    match window.stand {
        Stand::Scratchpad { .. } => 2,
        _ if session.focus.as_ref() == Some(on) => 0,
        _ if session.shown.iter().any(|(_, shown)| shown == on) => 1,
        _ => 2,
    }
}

fn program(session: &Session, process: u32) -> Option<&str> {
    let found = session.programs.iter().find(|p| p.0 == process)?;
    std::str::from_utf8(&found.1).ok()
}

#[cfg(test)]
mod tests {
    use layout::{MonitorId, Width};

    use super::*;

    fn window(app: &str, process: u32, workspace: &str) -> Window {
        Window {
            app: app.into(),
            process,
            workspace: workspace.into(),
            stand: Stand::Tiled {
                column: 0,
                row: 0,
                width: Width::Auto,
                pinned: false,
                share: None,
            },
            fullscreen: false,
            focused: false,
        }
    }

    fn entry(id: &str, terminal: bool) -> Entry {
        Entry {
            id: id.into(),
            argv: vec![format!("run-{id}")],
            terminal,
            ..Entry::default()
        }
    }

    fn planned(windows: Vec<Window>, programs: Vec<(u32, Vec<u8>)>) -> Plan {
        let session = Session {
            shown: vec![
                (MonitorId::new("a", "b", "c"), "2".into()),
                (MonitorId::new("a", "b", "d"), "3".into()),
            ],
            focus: Some("3".into()),
            windows,
            programs,
            ..Session::default()
        };
        let entries = [entry("web", false), entry("term", true)];
        plan(session, &entries, |program| program != "/gone")
    }

    fn by(plan: &Plan) -> Vec<(&str, u32)> {
        let windows = plan.session.windows.iter();
        windows.map(|w| (w.app.as_str(), w.process)).collect()
    }

    #[test]
    fn windows_of_one_process_come_by_one_start() {
        let windows = vec![window("web", 4, "1"), window("web", 4, "2")];
        let plan = planned(windows, Vec::new());
        assert_eq!(plan.starts, [["run-web"]]);
        assert_eq!(by(&plan), [("web", 0), ("web", 0)]);
    }

    #[test]
    fn a_terminals_windows_get_a_start_each_also_of_one_process() {
        let windows = vec![window("term", 4, "1"); 3];
        let plan = planned(windows, Vec::new());
        assert_eq!(plan.starts, [["run-term"]; 3]);
        assert_eq!(by(&plan), [("term", 0), ("term", 1), ("term", 2)]);
    }

    #[test]
    fn what_is_seen_first_is_started_first_and_the_windows_keep_their_order() {
        let windows = vec![
            window("web", 1, "1"),
            window("web", 2, "2"),
            window("web", 3, "3"),
        ];
        let plan = planned(windows, Vec::new());
        assert_eq!(by(&plan), [("web", 2), ("web", 1), ("web", 0)]);
        assert_eq!(plan.starts.len(), 3);
    }

    #[test]
    fn accepts_a_program_without_an_entry_that_is_still_there() {
        let plan = planned(vec![window("own", 7, "1")], vec![(7, b"/opt/own".into())]);
        assert_eq!(plan.starts, [["/opt/own"]]);
    }

    #[test]
    fn rejects_windows_nothing_is_known_to_start() {
        let windows = vec![
            window("args", 7, "1"),
            window("gone", 8, "1"),
            window("odd", 9, "1"),
            window("web", 1, "1"),
        ];
        let programs = vec![(8, b"/gone".into()), (9, b"/\xff".into())];
        let plan = planned(windows, programs);
        assert_eq!(by(&plan), [("web", 0)]);
        assert_eq!(plan.starts, [["run-web"]]);
    }
}
