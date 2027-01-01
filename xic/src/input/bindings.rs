//! The keybinds of SPEC.md on evdev key codes (physical keys) and the
//! standard xkb modifier bits. Pure: a key and the held modifiers give a
//! command or nothing.

use layout::{Action, Horizontal, Vertical, WorkspaceId};

use super::shortcut::Shortcut;

pub mod named;
mod switch;

pub use switch::{Switch, switching};

pub mod key {
    //! The evdev codes we bind.
    pub const LEFT_ALT: u32 = 56;
    pub const LEFT_META: u32 = 125;
    pub const RIGHT_META: u32 = 126;
    pub const DIGIT_1: u32 = 2;
    pub const DIGIT_0: u32 = 11;
    pub const MINUS: u32 = 12;
    pub const EQUAL: u32 = 13;
    pub const BACKSPACE: u32 = 14;
    pub const TAB: u32 = 15;
    /// The key above Tab, whatever a keymap prints on it.
    pub const GRAVE: u32 = 41;
    pub const Q: u32 = 16;
    pub const S: u32 = 31;
    pub const R: u32 = 19;
    pub const O: u32 = 24;
    pub const P: u32 = 25;
    pub const A: u32 = 30;
    pub const D: u32 = 32;
    pub const ENTER: u32 = 28;
    pub const F: u32 = 33;
    pub const H: u32 = 35;
    pub const J: u32 = 36;
    pub const K: u32 = 37;
    pub const L: u32 = 38;
    pub const COMMA: u32 = 51;
    pub const DOT: u32 = 52;
    pub const UP: u32 = 103;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const DOWN: u32 = 108;
    pub const ESC: u32 = 1;
    pub const W: u32 = 17;
    pub const V: u32 = 47;
    pub const C: u32 = 46;
    pub const MUTE: u32 = 113;
    pub const VOLUME_DOWN: u32 = 114;
    pub const VOLUME_UP: u32 = 115;
    pub const NEXT_SONG: u32 = 163;
    pub const PLAY_PAUSE: u32 = 164;
    pub const PREVIOUS_SONG: u32 = 165;
    pub const BRIGHTNESS_DOWN: u32 = 224;
    pub const BRIGHTNESS_UP: u32 = 225;
    pub const MIC_MUTE: u32 = 248;
    /// Print Screen, which evdev names SysRq.
    pub const PRINT: u32 = 99;
    pub const SPACE: u32 = 57;
    pub const KEYPAD_ENTER: u32 = 96;
    pub const F1: u32 = 59;
    pub const F2: u32 = 60;
    pub const F10: u32 = 68;
    pub const F11: u32 = 87;
    pub const F12: u32 = 88;
}

/// The modifiers held, as the keyboard reports them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Held {
    /// From the xkb real modifier mask: Shift, Control, Mod1 (Alt) and Mod4
    /// (Super) have fixed places in it.
    pub fn from_xkb(mask: u32) -> Self {
        Held {
            shift: mask & 0x01 != 0,
            ctrl: mask & 0x04 != 0,
            alt: mask & 0x08 != 0,
            logo: mask & 0x40 != 0,
        }
    }

    /// The same where Alt without Super is Mod, if `alt_is_mod`: Ctrl then
    /// stands in for `Mod+Alt`'s Alt.
    pub fn with_mod(self, alt_is_mod: bool) -> Self {
        match alt_is_mod && self.alt && !self.logo {
            true => Held {
                logo: true,
                alt: self.ctrl,
                ctrl: false,
                ..self
            },
            false => self,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Layout(Action),
    /// Show or hide the debug overlay.
    ToggleOverlay,
    /// Let fullscreen clients' buffers go to the display as they are, or not.
    ToggleDirectScanout,
    /// Start a program.
    Spawn(Spawn),
    /// Freeze the picture and have the user pick a screenshot from it.
    PickShot,
    /// A screenshot of the focused monitor.
    ShootMonitor,
    /// Pin a live preview of the focused window, or let it go.
    TogglePin,
    /// Save the game's last seconds, on the key the user chose.
    SaveClip,
    /// Save the last seconds of all sound, on the key the user chose.
    SaveSound,
    /// Record something, or end that, on the key the user chose.
    Record,
    /// One of the shell's own keys: it is told.
    Shell(Shortcut),
    /// Choose among the windows: Alt+Tab.
    Switch(Switch),
    /// Leave xic (the emergency exit).
    Quit,
    /// Something of the session on hardware; nested, the host has it.
    Session(Session),
}

/// What the keyboard asks of the session xic runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Session {
    /// Show this virtual terminal.
    SwitchVt(u32),
    /// The keymap's next layout.
    NextLayout,
}

/// The terminal `Ctrl+Alt+` this function key shows.
fn terminal(code: u32) -> Option<u32> {
    match code {
        key::F1..=key::F10 => Some(code - key::F1 + 1),
        key::F11 => Some(11),
        key::F12 => Some(12),
        _ => None,
    }
}

/// The programs SPEC.md binds keys to; `config` says what each one runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spawn {
    Terminal,
    Launcher,
    Pulse,
    /// What was copied. Shown already, it goes again.
    Copies,
    PowerMenu,
    Lock,
    Wallpaper,
    WallpaperPicker,
    VolumeUp,
    VolumeDown,
    Mute,
    MicMute,
    BrightnessUp,
    BrightnessDown,
    PlayPause,
    NextSong,
    PreviousSong,
}

/// Keys of their own, bound whatever is held.
fn hardware(code: u32) -> Option<Spawn> {
    Some(match code {
        key::VOLUME_UP => Spawn::VolumeUp,
        key::VOLUME_DOWN => Spawn::VolumeDown,
        key::MUTE => Spawn::Mute,
        key::MIC_MUTE => Spawn::MicMute,
        key::BRIGHTNESS_UP => Spawn::BrightnessUp,
        key::BRIGHTNESS_DOWN => Spawn::BrightnessDown,
        key::PLAY_PAUSE => Spawn::PlayPause,
        key::NEXT_SONG => Spawn::NextSong,
        key::PREVIOUS_SONG => Spawn::PreviousSong,
        _ => return None,
    })
}

/// Print has a screenshot picked, Shift+Print takes the monitor; with
/// anything else held it is no bind.
fn screenshot(code: u32, held: Held) -> Option<Command> {
    let alone = !held.ctrl && !held.alt && !held.logo;
    match (code == key::PRINT && alone, held.shift) {
        (true, false) => Some(Command::PickShot),
        (true, true) => Some(Command::ShootMonitor),
        (false, _) => None,
    }
}

/// The `Mod` binds that start programs.
fn launched(code: u32, shift: bool) -> Option<Spawn> {
    Some(match (code, shift) {
        (key::ENTER, false) => Spawn::Terminal,
        (key::BACKSPACE, false) => Spawn::Launcher,
        (key::ESC, false) => Spawn::PowerMenu,
        (key::ESC, true) => Spawn::Pulse,
        (key::C, false) => Spawn::Copies,
        (key::W, false) => Spawn::Wallpaper,
        (key::W, true) => Spawn::WallpaperPicker,
        _ => return None,
    })
}

/// The held modifiers as the binds see them.
struct Chord {
    shift: bool,
    /// The second modifier of `Mod+Alt` binds.
    alt: bool,
}

/// `None` unless Mod is held and nothing that no bind uses.
fn chord(held: Held, alt_is_mod: bool) -> Option<Chord> {
    let held = held.with_mod(alt_is_mod);
    (held.logo && !held.ctrl).then_some(Chord {
        shift: held.shift,
        alt: held.alt,
    })
}

/// The ways out, whatever Mod is and whatever the user changed.
pub fn fixed(code: u32, held: Held) -> Option<Command> {
    if code == key::BACKSPACE && held.ctrl && held.alt {
        return Some(Command::Quit);
    }
    let vt = terminal(code).filter(|_| held.ctrl && held.alt && !held.logo)?;
    Some(Command::Session(Session::SwitchVt(vt)))
}

/// The command of a key press as xic comes: the user may have changed it
/// (`input/binds.rs`).
pub fn press(code: u32, held: Held, alt_is_mod: bool) -> Option<Command> {
    if let Some(command) = fixed(code, held) {
        return Some(command);
    }
    if let Some(spawn) = hardware(code) {
        return Some(Command::Spawn(spawn));
    }
    if let Some(command) = screenshot(code, held) {
        return Some(command);
    }
    if let Some(step) = switch::starting(code, held) {
        return Some(Command::Switch(step));
    }
    // `Mod+Ctrl+L`: only with Super, since with `alt_is_mod` it means
    // something else.
    if code == key::L && held.logo && held.ctrl && !held.alt && !held.shift {
        return Some(Command::Spawn(Spawn::Lock));
    }
    let chord = chord(held, alt_is_mod)?;
    if code == key::P && !chord.shift && !chord.alt {
        return Some(Command::TogglePin);
    }
    if code == key::O && chord.shift && !chord.alt {
        return Some(Command::ToggleOverlay);
    }
    if code == key::D && chord.shift && !chord.alt {
        return Some(Command::ToggleDirectScanout);
    }
    if code == key::SPACE && !chord.shift && !chord.alt {
        return Some(Command::Session(Session::NextLayout));
    }
    if let Some(spawn) = launched(code, chord.shift).filter(|_| !chord.alt) {
        return Some(Command::Spawn(spawn));
    }
    let action = match (chord.shift, chord.alt) {
        (false, false) => plain(code),
        (true, false) => shifted(code),
        (false, true) => with_alt(code),
        (true, true) => None,
    };
    action.map(Command::Layout)
}

/// Whether a command works while the session is locked: leaving xic, the
/// media keys, and the lock bind, which starts a locker should the last have
/// died.
pub fn while_locked(command: &Command) -> bool {
    match command {
        // Another terminal or another layout gives nothing of this session
        // away; the locker's password may need the other layout.
        Command::Quit | Command::Session(_) => true,
        Command::Spawn(spawn) => !matches!(
            spawn,
            Spawn::Terminal
                | Spawn::Launcher
                | Spawn::Pulse
                | Spawn::Copies
                | Spawn::PowerMenu
                | Spawn::Wallpaper
                | Spawn::WallpaperPicker
        ),
        Command::Layout(_)
        | Command::ToggleOverlay
        | Command::ToggleDirectScanout
        | Command::PickShot
        | Command::TogglePin
        | Command::SaveClip
        | Command::SaveSound
        | Command::Record
        | Command::Shell(_)
        | Command::ShootMonitor
        | Command::Switch(_) => false,
    }
}

/// Whether a command takes the pointer back from whoever holds it, as what
/// leaves a window does: not what is pressed in the middle of a game, as the
/// media keys and the screenshots are, not Alt+Tab, which takes the keyboard
/// and with it any hold on the pointer only while it lasts, and not the
/// emergency exit.
pub fn frees_pointer(command: &Command) -> bool {
    !matches!(
        command,
        Command::Quit
            | Command::Switch(_)
            | Command::SaveClip
            | Command::SaveSound
            | Command::Record
            | Command::Shell(_)
            | Command::PickShot
            | Command::ShootMonitor
            | Command::Spawn(
                Spawn::VolumeUp
                    | Spawn::VolumeDown
                    | Spawn::Mute
                    | Spawn::MicMute
                    | Spawn::BrightnessUp
                    | Spawn::BrightnessDown
                    | Spawn::PlayPause
                    | Spawn::NextSong
                    | Spawn::PreviousSong
            )
    )
}

/// Whether holding the keys of an action does it again and again: focusing,
/// moving and resizing, not opening, closing, toggling or going to a workspace
/// by its number.
pub fn repeats(action: &Action) -> bool {
    matches!(
        action,
        Action::FocusColumn(_)
            | Action::FocusWindow(_)
            | Action::MoveColumn { .. }
            | Action::MoveAside(_)
            | Action::MoveWindow(_)
            | Action::ConsumeOrExpel(_)
            | Action::CyclePresetWidth
            | Action::GrowWidth
            | Action::ShrinkWidth
    )
}

/// Whether the held modifiers make a press of a pointer button a drag:
/// `Mod` alone.
pub fn drag(held: Held, alt_is_mod: bool) -> bool {
    chord(held, alt_is_mod).is_some_and(|c| !c.shift && !c.alt)
}

/// Which way `Mod` plus the wheel steps through workspaces.
pub fn wheel(down: bool, held: Held, alt_is_mod: bool) -> Option<Vertical> {
    let chord = chord(held, alt_is_mod)?;
    let to = if down { Vertical::Down } else { Vertical::Up };
    (!chord.shift && !chord.alt).then_some(to)
}

/// The workspace of a digit key: 1 to 9, then 0 as the tenth.
fn workspace(code: u32) -> Option<WorkspaceId> {
    (key::DIGIT_1..=key::DIGIT_0)
        .contains(&code)
        .then(|| WorkspaceId((code - key::DIGIT_1) as usize))
}

fn sideways(code: u32) -> Option<Horizontal> {
    match code {
        key::H | key::LEFT => Some(Horizontal::Left),
        key::L | key::RIGHT => Some(Horizontal::Right),
        _ => None,
    }
}

fn upright(code: u32) -> Option<Vertical> {
    match code {
        key::K | key::UP => Some(Vertical::Up),
        key::J | key::DOWN => Some(Vertical::Down),
        _ => None,
    }
}

fn plain(code: u32) -> Option<Action> {
    if let Some(to) = sideways(code) {
        return Some(Action::FocusColumn(to));
    }
    if let Some(to) = upright(code) {
        return Some(Action::FocusWindow(to));
    }
    Some(match code {
        key::R => Action::CyclePresetWidth,
        key::MINUS => Action::ShrinkWidth,
        key::EQUAL => Action::GrowWidth,
        key::F => Action::TogglePinFull,
        key::Q => Action::CloseFocused,
        key::V => Action::ToggleFloating,
        key::S => Action::ToggleScratchpad,
        key::TAB => Action::ToggleOverview,
        _ => Action::FocusWorkspace(workspace(code)?),
    })
}

fn shifted(code: u32) -> Option<Action> {
    if let Some(to) = sideways(code) {
        return Some(Action::MoveAside(to));
    }
    if let Some(to) = upright(code) {
        return Some(Action::MoveWindow(to));
    }
    let stay = |to| Action::MoveColumn { to, cross: false };
    Some(match code {
        key::COMMA => stay(Horizontal::Left),
        key::DOT => stay(Horizontal::Right),
        key::F => Action::ToggleFullscreen,
        key::V => Action::ToggleFloatingFocus,
        key::S => Action::SendToScratchpad,
        _ => Action::MoveColumnToWorkspace(workspace(code)?),
    })
}

fn with_alt(code: u32) -> Option<Action> {
    match code {
        key::H => Some(Action::ConsumeOrExpel(Horizontal::Left)),
        key::L => Some(Action::ConsumeOrExpel(Horizontal::Right)),
        _ => None,
    }
}

#[cfg(test)]
mod listed;
#[cfg(test)]
mod tests;
