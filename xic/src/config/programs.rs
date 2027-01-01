//! The programs that keys start.

use crate::input::bindings::Spawn;

/// The app id of the window the copies are shown in, by which it floats and is
/// found again.
pub const COPIES_APP: &str = "xic.copies";

/// That of the one a screenshot is drawn on in, which floats too.
pub const SHOTS_APP: &str = "xic.shots";

/// Runs xiq: the installed one, or the file `XIC_XIQ` names, as for trying a
/// build before installing it.
macro_rules! xiq {
    ($args:literal) => {
        &[
            "sh",
            "-c",
            concat!("exec \"${XIC_XIQ:-$HOME/.local/bin/xiq}\" ", $args),
        ]
    };
}

/// Tells of a saved screenshot, whose file and title follow, with a button that
/// opens it to be drawn on. `notify-send` knows buttons only from 0.8 on, and
/// fails before it has told anything where it does not.
pub const SHOT_TELLER: &[&str] = &[
    "sh",
    "-c",
    "said=$(notify-send --action=edit=Edit -i \"$1\" \"$2\" \"$1\" 2>/dev/null) || \
     exec notify-send -i \"$1\" \"$2\" \"$1\"; \
     [ \"$said\" = edit ] || exit 0; \
     exec \"${XIC_XIQ:-$HOME/.local/bin/xiq}\" terminal --app-id xic.shots shots \"$1\"",
    "sh",
];

/// What the program binds of SPEC.md run.
pub fn command(spawn: Spawn) -> &'static [&'static str] {
    match spawn {
        // The one chosen in the settings, which xiq knows. When that gives up
        // at once, or there is no xiq, hyq takes its place (installed for the
        // user alone), then ghostty and then foot: a way in is always left.
        // ghostty must not hand the window to an instance running on the host.
        Spawn::Terminal => &[
            "sh",
            "-c",
            "PATH=$PATH:$HOME/.local/bin; \
             tried() { start=$(date +%s); \"$@\" && exit; \
             [ $(($(date +%s) - start)) -lt 5 ] || exit; }; \
             tried \"${XIC_XIQ:-$HOME/.local/bin/xiq}\" terminal; \
             tried hyq; tried ghostty --gtk-single-instance=false; exec foot",
        ],
        Spawn::Launcher => xiq!("launcher toggle"),
        Spawn::PowerMenu => xiq!("launcher power"),
        Spawn::Pulse => xiq!("terminal pulse"),
        Spawn::Copies => xiq!("terminal --app-id xic.copies copies"),
        Spawn::Lock => xiq!("lock"),
        Spawn::Wallpaper => xiq!("wallpaper next"),
        Spawn::WallpaperPicker => xiq!("wallpaper picker"),
        Spawn::VolumeUp => xiq!("volume up"),
        Spawn::VolumeDown => xiq!("volume down"),
        Spawn::Mute => xiq!("volume toggle-mute"),
        Spawn::MicMute => &["wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"],
        Spawn::BrightnessUp => xiq!("brightness up"),
        Spawn::BrightnessDown => xiq!("brightness down"),
        Spawn::PlayPause => xiq!("media play-pause"),
        Spawn::NextSong => xiq!("media next"),
        Spawn::PreviousSong => xiq!("media previous"),
    }
}
