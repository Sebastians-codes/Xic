//! What a key does, by a name: for `xic set binds`, and for the shell, which
//! shows the user what a key is.

use layout::Horizontal::{Left, Right};
use layout::Vertical::{Down, Up};
use layout::{Action, Horizontal, WorkspaceId};

use super::{Command, Session, Spawn, Switch};

/// What the user can have a key do. Going to a workspace and moving to one
/// are [`GOING`] and [`MOVING`], and a key of the shell's is [`SHELL`].
static NAMED: [(&str, Command); 46] = [
    act("focus-left", Action::FocusColumn(Left)),
    act("focus-right", Action::FocusColumn(Right)),
    act("focus-up", Action::FocusWindow(Up)),
    act("focus-down", Action::FocusWindow(Down)),
    act("move-left", Action::MoveAside(Left)),
    act("move-right", Action::MoveAside(Right)),
    act("move-up", Action::MoveWindow(Up)),
    act("move-down", Action::MoveWindow(Down)),
    act("stack-left", Action::ConsumeOrExpel(Left)),
    act("stack-right", Action::ConsumeOrExpel(Right)),
    act("move-column-left", column(Left)),
    act("move-column-right", column(Right)),
    act("next-width", Action::CyclePresetWidth),
    act("narrower", Action::ShrinkWidth),
    act("wider", Action::GrowWidth),
    act("maximize", Action::TogglePinFull),
    act("fullscreen", Action::ToggleFullscreen),
    act("close", Action::CloseFocused),
    act("overview", Action::ToggleOverview),
    act("float", Action::ToggleFloating),
    act("focus-floating", Action::ToggleFloatingFocus),
    act("put-away", Action::SendToScratchpad),
    act("bring-back", Action::ToggleScratchpad),
    ("small-picture", Command::TogglePin),
    ("screenshot", Command::PickShot),
    ("screenshot-monitor", Command::ShootMonitor),
    ("next-language", Command::Session(Session::NextLayout)),
    ("frame-times", Command::ToggleOverlay),
    ("direct-scanout", Command::ToggleDirectScanout),
    run("terminal", Spawn::Terminal),
    run("launcher", Spawn::Launcher),
    run("pulse", Spawn::Pulse),
    run("copies", Spawn::Copies),
    run("power-menu", Spawn::PowerMenu),
    run("lock", Spawn::Lock),
    run("next-wallpaper", Spawn::Wallpaper),
    run("pick-wallpaper", Spawn::WallpaperPicker),
    run("volume-up", Spawn::VolumeUp),
    run("volume-down", Spawn::VolumeDown),
    run("mute", Spawn::Mute),
    run("mute-microphone", Spawn::MicMute),
    run("brightness-up", Spawn::BrightnessUp),
    run("brightness-down", Spawn::BrightnessDown),
    run("play-pause", Spawn::PlayPause),
    run("next-song", Spawn::NextSong),
    run("previous-song", Spawn::PreviousSong),
];

const GOING: [&str; 10] = [
    "workspace-1",
    "workspace-2",
    "workspace-3",
    "workspace-4",
    "workspace-5",
    "workspace-6",
    "workspace-7",
    "workspace-8",
    "workspace-9",
    "workspace-10",
];
const MOVING: [&str; 10] = [
    "move-to-workspace-1",
    "move-to-workspace-2",
    "move-to-workspace-3",
    "move-to-workspace-4",
    "move-to-workspace-5",
    "move-to-workspace-6",
    "move-to-workspace-7",
    "move-to-workspace-8",
    "move-to-workspace-9",
    "move-to-workspace-10",
];

/// The shell is told of the key, which it has for something of its own.
pub const SHELL: &str = "shell";

const fn act(name: &'static str, action: Action) -> (&'static str, Command) {
    (name, Command::Layout(action))
}

const fn run(name: &'static str, spawn: Spawn) -> (&'static str, Command) {
    (name, Command::Spawn(spawn))
}

const fn column(to: Horizontal) -> Action {
    Action::MoveColumn { to, cross: false }
}

/// What the user means by a name; `None` for what no key can be given:
/// Alt+Tab's steps end with Alt, and the clips' keys have settings.
pub fn named(name: &str) -> Option<Command> {
    let at = |names: &[&str]| names.iter().position(|n| *n == name).map(WorkspaceId);
    let one = NAMED.iter().find(|n| n.0 == name);
    let workspace = || {
        let going = at(&GOING).map(Action::FocusWorkspace);
        going.or_else(|| at(&MOVING).map(Action::MoveColumnToWorkspace))
    };
    one.map(|n| n.1.clone())
        .or_else(|| workspace().map(Command::Layout))
}

/// The name of what a key does. What cannot be given to a key has one too;
/// a key that has a setting is called as that is. Empty for what no key does.
pub fn name(command: &Command) -> &'static str {
    let at = |names: [&'static str; 10], to: &WorkspaceId| names.get(to.0).copied();
    match command {
        Command::Layout(Action::FocusWorkspace(to)) => at(GOING, to).unwrap_or_default(),
        Command::Layout(Action::MoveColumnToWorkspace(to)) => at(MOVING, to).unwrap_or_default(),
        Command::Shell(_) => SHELL,
        Command::SaveClip => "clip-key",
        Command::SaveSound => "sound-key",
        Command::Record => "record-key",
        Command::Switch(Switch::Step {
            same_app: false, ..
        }) => "switch-window",
        Command::Switch(_) => "switch-window-of-app",
        Command::Session(Session::SwitchVt(_)) => "text-terminal",
        Command::Quit => "leave",
        other => {
            let known = NAMED.iter().find(|n| n.1 == *other);
            known.map_or("", |n| n.0)
        }
    }
}

/// Every name that [`named`] knows.
pub fn names() -> impl Iterator<Item = &'static str> {
    let single = NAMED.iter().map(|n| n.0);
    single.chain(GOING).chain(MOVING)
}

#[cfg(test)]
mod tests {
    use super::super::{Held, press};
    use super::*;

    #[test]
    fn accepts_every_name_and_says_it_of_what_it_means() {
        for one in names() {
            assert_eq!(name(&named(one).unwrap()), one);
        }
        let all: std::collections::HashSet<_> = names().collect();
        assert_eq!(all.len(), names().count(), "one of them is there twice");
    }

    #[test]
    fn rejects_what_cannot_be_given_to_a_key() {
        for one in ["", "Close", "leave", "workspace-11", "clip-key", SHELL] {
            assert_eq!(named(one), None, "{one:?}");
        }
    }

    /// Whatever a key does as xic comes, the user can have on another key;
    /// what they cannot is called something all the same.
    #[test]
    fn whatever_a_key_does_has_a_name() {
        for code in 0..=255 {
            for mask in [0x00, 0x01, 0x08, 0x09, 0x0c, 0x40, 0x41, 0x44, 0x48] {
                let Some(command) = press(code, Held::from_xkb(mask), false) else {
                    continue;
                };
                let one = name(&command);
                assert_ne!(one, "", "{command:?}");
                let bound_for_good = matches!(
                    command,
                    Command::Switch(_) | Command::Quit | Command::Session(Session::SwitchVt(_))
                );
                let given = (!bound_for_good).then_some(command);
                assert_eq!(named(one), given);
            }
        }
    }
}
