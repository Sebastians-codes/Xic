//! What is written down of the open windows.

use layout::WindowId;

use super::EventLoop;
use crate::backend::control::peer;
use crate::backend::state_file::Note;
use crate::reopen::{self, MOST_WINDOWS, Session, Window};
use crate::server::Whose;

/// Tells processes apart while a note is made.
#[derive(PartialEq)]
enum Process<'a> {
    Known(u32),
    /// Which of the X11 programs it is only the app id tells.
    X11(&'a str),
    /// Not told of by the kernel: each window counts alone.
    Unknown(WindowId),
}

impl EventLoop {
    /// The open windows as they are now.
    pub(super) fn note(&self) -> Note {
        let mut session = self.arrangement();
        let layout = self.desktop.layout();
        let mut processes: Vec<Process<'_>> = Vec::new();
        for (window, seat) in layout.seats() {
            let client = self.desktop.client_of(window);
            let Some((app, whose)) = client.and_then(|c| self.server.remembered(c)) else {
                continue;
            };
            let process = match whose {
                Whose::X11 => Process::X11(app),
                Whose::Process(socket) => {
                    peer::process(socket).map_or(Process::Unknown(window), Process::Known)
                }
            };
            let number = processes.iter().position(|p| *p == process);
            let number = number.unwrap_or_else(|| {
                processes.push(process);
                processes.len() - 1
            });
            let workspace = layout.workspace(seat.workspace);
            session.windows.push(Window {
                app: app.to_owned(),
                process: number as u32,
                workspace: workspace.map_or("", |w| w.name()).to_owned(),
                stand: seat.stand,
                fullscreen: seat.fullscreen,
                focused: seat.focused,
            });
            if session.windows.len() == MOST_WINDOWS {
                break;
            }
        }
        let mut text = String::new();
        reopen::write(&session, &mut text);
        let known = processes.iter().zip(0..).filter_map(|(p, number)| match p {
            Process::Known(process) => Some((number, *process)),
            _ => None,
        });
        Note {
            text,
            processes: known.collect(),
        }
    }

    /// The monitors and workspaces as they are now, with no window yet.
    fn arrangement(&self) -> Session {
        let layout = self.desktop.layout();
        let name = |ws| layout.workspace(ws).map(|w| w.name().to_owned());
        let shown = layout.shown();
        let shown = shown.filter_map(|ws| Some((layout.workspace_monitor(ws)?.clone(), name(ws)?)));
        let homes = (0..layout.workspaces().len()).map(layout::WorkspaceId);
        let homes = homes.filter_map(|ws| Some((name(ws)?, layout.workspace_monitor(ws)?.clone())));
        Session {
            shown: shown.collect(),
            homes: homes.collect(),
            focus: name(layout.current_workspace()),
            ..Session::default()
        }
    }
}
