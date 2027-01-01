//! What xic's settings are called for a person, and where each is on the
//! panel. xic owns the list of them (`services::compositor::Setting`): one that
//! is not here is shown under xic's own name on the Advanced page.

use super::*;
use crate::services::compositor::xic::theme;

/// How a number is said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    None,
    /// The number and what it is of.
    Of(&'static str),
    /// A share, 0 to 1, said as so many percent.
    Share,
}

#[derive(Debug)]
pub struct Known {
    /// xic's own name for it.
    pub name: &'static str,
    pub title: &'static str,
    pub says: &'static str,
    pub unit: Unit,
    /// What its choices are called, in their order.
    pub choices: &'static [&'static str],
    /// More words it is found by.
    pub words: &'static str,
}

const fn row(name: &'static str, title: &'static str, says: &'static str, words: &'static str) -> Known {
    Known { name, title, says, unit: Unit::None, choices: &[], words }
}

const fn number(name: &'static str, title: &'static str, says: &'static str, unit: Unit, words: &'static str) -> Known {
    Known { unit, ..row(name, title, says, words) }
}

/// A heading on a page and the settings under it, in their order.
type Group = (u8, &'static str, &'static [Known]);

const PX: Unit = Unit::Of("px");
const MS: Unit = Unit::Of("ms");

const GROUPS: [Group; 15] = [
    (PAGE_WINDOWS, "New windows", &[Known { choices: &["Tiled", "Floating"], ..row("new-windows", "Windows are", "but on workspaces you switched with the icon in the bar", "floating tiling mode float tile default") }]),
    (PAGE_WINDOWS, "Titlebars", &[
        row("titlebars", "Titlebars", "for windows without one: drag to move, minimize, maximize or close", "title bar decoration header minimize maximize close button drag"),
    ]),
    (PAGE_WINDOWS, "Widths and space", &[
        number("default-width", "Width of a new window", "a share of the screen", Unit::Share, "column size"),
        row("presets", "Widths to switch between", "Mod+R goes through these", "column size presets"),
        number("width-step", "Wider or narrower by", "each time you press the keys for it", Unit::Share, "resize"),
        number("min-width", "Narrowest window", "a share of the screen", Unit::Share, "smallest"),
        number("gaps", "Space between windows", "", PX, "gaps margin"),
    ]),
    (PAGE_WINDOWS, "Moving about", &[
        Known { choices: &["Only as far as needed", "To the middle"], ..row("view-mode", "A window you go to moves", "", "scroll center snap view") },
        row("focus-follows-mouse", "Focus follows the mouse", "no click needed to type in a window", "pointer hover active"),
        number("wheel-cooldown-ms", "Rest between turns of the wheel", "so that one turn moves one window", MS, "scroll cooldown mouse"),
        number("swipe-speed", "Touchpad swipes", "how far the windows go", Unit::Of("px/mm"), "gesture speed scroll"),
        number("swipe-throw", "A flick carries on for", "", MS, "swipe throw touchpad gesture"),
    ]),
    (PAGE_WINDOWS, "After a restart", &[row("reopen", "Open the windows again", "where they were; otherwise you start with none", "session restore fresh")]),
    (PAGE_LOOKS, "Motion", &[
        row("animations", "Animations", "windows glide, open and close softly", "motion"),
        number("animation-ms", "Opening and closing takes", "", MS, "animation speed duration"),
        number("spring-stiffness", "Speed of gliding", "higher arrives sooner", Unit::None, "spring stiffness animation scroll"),
        number("focus-fade-ms", "The border comes along in", "to the window you go to, the shadow with it", MS, "focus ring fade frame"),
    ]),
    (PAGE_LOOKS, "Corners", &[
        number("corner-radius", "Round corners of windows", "", PX, "radius"),
        number("layer-corner-radius", "Round corners of panels", "of programs that are not xiq", PX, "radius layer"),
    ]),
    (PAGE_LOOKS, "See-through windows", &[
        number("active-opacity", "The window you are in", "100% lets nothing through", Unit::Share, "opacity transparent"),
        number("inactive-opacity", "The others", "", Unit::Share, "opacity transparent inactive"),
        row("xray", "See through to the wallpaper", "not to the windows behind", "xray transparent glass"),
        row("blur", "Blur what is behind", "", "glass frosted"),
        number("blur-passes", "Strength of the blur", "", Unit::None, "passes glass"),
        number("blur-offset", "Spread of the blur", "", PX, "offset glass"),
        number("blur-ceiling", "Brightest it may be behind", "keeps text readable", Unit::Of("%"), "blur ceiling white"),
        row("xray-panels", "Panels blur only the wallpaper", "not the windows behind them", "xray transparent glass bar"),
    ]),
    (PAGE_LOOKS, "Shadow", &[
        row("shadow", "Shadow under windows", "", "drop"),
        number("shadow-radius", "Softness", "", PX, "shadow radius blur"),
        number("shadow-offset", "Hangs down by", "", PX, "shadow offset"),
        row("shadow-colour", "Colour of the shadow", "", "color"),
        number("shadow-strength", "Strength", "", Unit::Share, "shadow"),
        number("shadow-inactive", "Under the other windows", "", Unit::Share, "shadow strength inactive"),
    ]),
    (PAGE_LOOKS, "Behind the windows", &[row("background", "Background", "where there is no wallpaper", "colour color")]),
    (PAGE_GAMES, "While a game fills the screen", &[
        row("game-mode", "Game mode", "gives the game all the speed there is", "fullscreen performance"),
        row("game-notifications", "Keep notifications quiet", "", "do not disturb"),
        row("game-night-light", "Night light off", "for the game's own colours", ""),
        row("game-builds", "Hold programs being built back", "one at a time, so the game stays smooth", "compile cargo nice"),
    ]),
    (PAGE_GAMES, "Clips", &[
        row("clips", "Keep a game's last moments", "a key saves them as a clip", "replay buffer record xlip"),
        number("clip-seconds", "How much of it", "from the next game on", Unit::Of("s"), "clip length seconds replay"),
        row("clip-key", "Key that saves a clip", "", "shortcut replay"),
        row("record-key", "Key that starts and stops a recording", "of a window, an area or a screen", "shortcut screen capture"),
        number("clip-megabits", "Quality", "more looks better and takes more room", Unit::Of("Mbit/s"), "clip megabits bitrate"),
        Known { choices: &["30 fps", "60 fps", "120 fps"], ..row("clip-rate", "Smoothness", "pictures a second, from the next game on", "fps frames rate 30 60 120 clip recording") },
        Known { choices: &["Everything", "The game", "Nothing"], ..row("clip-sound", "Sound in clips", "from the next game on", "audio") },
        row("clip-microphone", "Your voice too", "on a track of its own", "clip microphone audio"),
        row("sound-clips", "Always keep the last seconds of all sound", "in a game or not; a key saves them, for a video", "audio record only replay xlip"),
        row("sound-key", "Key that saves the sound", "", "audio shortcut replay"),
        row("sound-microphone", "Your voice with that sound", "", "audio microphone"),
    ]),
    (PAGE_KEYBOARD, "Keys", &[
        Known { choices: &["Escape", "Caps Lock", "Ctrl", "Super", "Backspace", "Nothing"], ..row("caps-lock", "Caps Lock is", "", "caps-lock capslock escape control remap swap") },
        row("super-launcher", "Super alone opens the launcher", "press it and let go, with no other key", "windows key meta start menu apps tap"),
    ]),
    (PAGE_COPIES, "What you copy", &[
        row("copies", "Keep what you copy", "to copy it again with Mod+C; off forgets all of it", "clipboard history clear"),
        Known { choices: &["10 min", "1 hour", "8 hours", "1 day", "Signing out"], ..row("copies-last", "Forget a copy after", "on the clipboard too", "clipboard history clear time expire delete") },
        number("copies-most", "How many", "the oldest goes for one more", Unit::None, "clipboard history limit number"),
    ]),
    (PAGE_XIC, "Drawing", &[
        row("overlay", "Let the screen's hardware help", "it mixes a video or a game in by itself, which saves power", "overlay plane"),
        row("direct-scanout", "Straight to the screen", "a full-screen window skips the drawing of the rest", "direct scanout"),
        // (Apps have the border, which is not here.)
        number("focus-ring-width", "Frame of xic's own test windows", "", PX, "focus ring border demo"),
    ]),
];

/// Those that other places see to: the bar the workspaces' windows, other pages the night light, the screens, the languages of
/// the keyboard, the programs no copy is kept from, and Settings → Theme with the one border, whose colours turn as xiq's do; the
/// soundboard has its keys itself.
const ELSEWHERE: [&str; 16] = ["binds", "copies-except", "shell-keys", "workspace-windows", "night-light", "night-temperature", "night-hours", "night-except", "night-fullscreen", "scale", "screens", "modes", "primary", "workspaces", "free-workspaces", "keyboard-layouts"];

fn elsewhere(name: &str) -> bool {
    ELSEWHERE.contains(&name) || theme::owns(name)
}

/// A setting by its place in what xic told of, and what is known of it.
pub type Told = (usize, Option<&'static Known>);

/// The settings for a page under their headings, each with its place in what
/// xic told of; the ones nobody here knows are on the Advanced page.
pub fn on(page: u8, told: &[crate::services::compositor::Setting]) -> Vec<(&'static str, Vec<Told>)> {
    let find = |name: &str| told.iter().position(|s| s.name == name);
    let mut groups: Vec<(&'static str, Vec<Told>)> = GROUPS
        .iter()
        .filter(|(p, ..)| *p == page)
        .map(|(_, name, all)| (*name, all.iter().filter_map(|k| Some((find(k.name)?, Some(k)))).collect()))
        .collect();
    if page == PAGE_XIC {
        let known = |name: &str| elsewhere(name) || GROUPS.iter().any(|(_, _, all)| all.iter().any(|k| k.name == name));
        groups.push(("Everything else", (0..told.len()).filter(|&i| !known(&told[i].name)).map(|i| (i, None)).collect()));
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_is_on_one_page_and_an_unknown_one_on_the_advanced() {
        let mut names: Vec<&str> = GROUPS.iter().flat_map(|(_, _, all)| all.iter().map(|k| k.name)).chain(ELSEWHERE).chain(theme::BORDER).collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
        let told = ["blur", "something-new", "scale", "gaps", "client-ring-width", theme::FADE, theme::TITLEBAR].map(|name| crate::services::compositor::Setting { name: name.into(), value: "1".into(), takes: String::new(), shape: String::new(), default: None, kept: false });
        let rows = |page| on(page, &told).into_iter().flat_map(|(_, rows)| rows.into_iter().map(|(i, _)| i)).collect::<Vec<_>>();
        assert_eq!((rows(PAGE_LOOKS), rows(PAGE_WINDOWS), rows(PAGE_XIC), rows(PAGE_GAMES)), (vec![0], vec![3], vec![1], vec![]));
    }
}
