//! The test client as xic's shell.

use std::fs::File;
use std::os::unix::fs::FileExt;

use wire::codec::Args;
use wire::proto::xic_shell_v1 as shell;

use super::{Seen, TestClient};

pub fn parse(opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    use shell::Event;
    Some(match Event::parse(opcode, args).unwrap() {
        Event::Workspace {
            workspace,
            name,
            output,
            state,
        } => Seen::Workspace {
            number: workspace,
            name: format!("{name}@{output}"),
            state,
        },
        Event::Window {
            window,
            workspace,
            state,
            app_id,
            title,
        } => Seen::Window {
            number: window,
            at: (workspace, state),
            name: format!("{app_id}: {title}"),
        },
        Event::WindowClosed { window } => Seen::WindowClosed(window),
        Event::FocusedOutput { output } => Seen::FocusedOutput(output.to_owned()),
        Event::Done => Seen::ShellDone,
        Event::Locked { locked } => Seen::ShellLocked(locked),
        Event::Quiet { quiet } => Seen::ShellQuiet(quiet),
        Event::Recording { on, past } => Seen::ShellRecording(on, past),
        Event::Key { key } => Seen::ShellKey(key.to_owned()),
        Event::Caught { key, does, outcome } => Seen::Caught(format!("{key}={does}"), outcome),
        Event::Choice { output } => Seen::Choice(output.to_owned()),
        Event::Label {
            kind,
            window,
            name,
            x,
            y,
            width,
            height,
        } => Seen::Label {
            what: (kind, window, name.to_owned()),
            at: (x, y, width, height),
        },
        Event::Setting {
            name, value, shape, ..
        } => Seen::Setting {
            name: name.to_owned(),
            value: value.to_owned(),
            shape: shape.to_owned(),
        },
        Event::Modes { output } => Seen::ShellModes(output.to_owned()),
        Event::Mode {
            width,
            height,
            refresh,
            state,
        } => Seen::ShellMode([width, height, refresh], state),
        Event::SettingDefault { name, value } => Seen::SettingDefault {
            name: name.to_owned(),
            value: value.to_owned(),
        },
        Event::Refused { name, why } => Seen::SetRefused(format!("{name}: {why}")),
        Event::Cards { output, chosen } => Seen::Cards {
            output: output.to_owned(),
            chosen,
        },
        Event::Place {
            window,
            x,
            y,
            width,
            height,
        } => Seen::Place {
            window,
            at: (x, y, width, height),
        },
        Event::Titlebar {
            window,
            width,
            height,
        } => Seen::Titlebar(window, (width, height)),
        Event::Card {
            window,
            x,
            y,
            width,
            height,
        } => Seen::Card {
            window,
            at: (x, y, width, height),
        },
        Event::Dumped { text, size } => {
            let mut bytes = vec![0; size as usize];
            File::from(text).read_exact_at(&mut bytes, 0).unwrap();
            Seen::Dumped(String::from_utf8(bytes).unwrap())
        }
    })
}

impl TestClient {
    pub fn act(&mut self, shell_id: u32, action: u32) {
        self.send(|out| shell::req::act(out, shell_id, action));
    }
}
