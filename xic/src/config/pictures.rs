//! What takes pictures of the screen: the portals and the programs they run.

use super::{Keep, Privileged, SCREEN_CAPTURE, Way};

/// The program that runs, whatever has been installed since under its name.
pub const OURSELVES: &str = "/proc/self/exe";
/// What this same program is called where programs are listed while it does
/// one of these, by its first argument.
pub const HELPERS: [(&str, &str); 6] = [
    ("portal", "xic-portal"),
    ("shot", "xic-shot"),
    ("clip", "xic-grec"),
    ("record", "xic-rec"),
    ("sound", "xic-sound"),
    ("copies", "xic-copies"),
];

/// Started with a session that has a D-Bus session bus of its own, for the day
/// ours fails: `xic-portals.conf` asks it for nothing. `-r` takes the bus name
/// from one left over.
pub const PORTAL: Privileged = Privileged {
    name: "the screen-share portal",
    argv: &["/usr/lib/xdg-desktop-portal-wlr", "-r"],
    enabled: SCREEN_CAPTURE,
    keep: Keep::Running,
    way: Way::Listening,
};

/// Our own, for screen sharing and screenshots: this same program, whatever has been installed
/// since. The desktop's `xic-portals.conf` says which of the two is asked.
/// Without a session bus of its own, xic starts it if [`PORTAL_VARIABLE`] says
/// `own`.
pub const SCREENCAST: Privileged = Privileged {
    name: "xic's own screen-share portal",
    argv: &[OURSELVES, "portal"],
    enabled: SCREEN_CAPTURE,
    keep: Keep::Running,
    way: Way::Listening,
};
/// Saves a screenshot and puts it on the clipboard: this same program, told
/// the picture's size and which part of it to take, the pixels its input.
pub const SHOT: &[&str] = &[OURSELVES, "shot"];
/// Keeps a game's last seconds and saves them: this same program, told the
/// connector, how many seconds, how many megabits each, how many pictures each,
/// whose sound, whether with the microphone, and the game's app id, process and
/// title.
pub const CLIP: &[&str] = &[OURSELVES, "clip"];
/// Records anything until it is told to end: this same program, told the
/// connector, what it is of, how many megabits and pictures a second, whose
/// sound, whether with the microphone, and the window's app id, process and
/// title.
pub const RECORD: &[&str] = &[OURSELVES, "record"];
/// Keeps the last seconds of all sound, or records it, with no pictures: this
/// same program, told `keep` and how many seconds, or `record`, and whether
/// with the microphone.
pub const SOUND: &[&str] = &[OURSELVES, "sound"];
/// Tells the user of a clip, or of a setting that did not work. Critical, or it would be held back until the game
/// is over; it goes by itself.
pub const CLIP_TELLER: &[&str] = &["notify-send", "-a", "xic", "-u", "critical", "-t", "3000"];
/// Whether clips are kept until `xic set clips` or the settings page says.
pub const CLIPS: bool = false;
pub const CLIP_SECONDS: u32 = 30;
pub const CLIP_MEGABITS: u32 = 60;
/// Pictures a second, and what can be asked for; a size too large for as many
/// has the most it can have of them.
pub const CLIP_RATE: u32 = 60;
pub const CLIP_RATES: [u32; 3] = [30, 60, 120];
/// Whether clips have every program's sound, each on a track of its own to be
/// chosen from later, only the game's, or none; and the user's voice.
pub const CLIP_SOUND: ClipSound = ClipSound::All;
pub const CLIP_MICROPHONE: bool = false;
/// Whether sound alone is kept all the time, game or not, and the user's voice
/// with it, which some headsets have worse sound for.
pub const SOUND_CLIPS: bool = false;
pub const SOUND_MICROPHONE: bool = false;
/// Tracks of sound a clip has at most: the game's, the microphone's, one each
/// for other programs, and the last for those too many.
pub const CLIP_TRACKS: usize = 8;
/// Names programs give their sound that say nothing of whose it is.
pub const NAMELESS: &[&str] = &[
    "webrtc",
    "alsa plug-in",
    "alsa playback",
    "chromium",
    "playback",
    "audio stream",
    "libcanberra",
    "sdl application",
    "java",
    "wine",
];
pub const PORTAL_VARIABLE: &str = "XIC_PORTAL";

/// Has the user drag a rectangle or click a point, for [`CAPTURER`]'s `-g`.
pub const POINTER_AREA: [&str; 1] = ["slurp"];
pub const POINTER_POINT: [&str; 2] = ["slurp", "-p"];
/// Captures the screen, or an area of it, into a picture.
pub const CAPTURER: &str = "grim";

/// Whose sound clips have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipSound {
    None,
    Game,
    All,
}

impl ClipSound {
    /// As the program that keeps clips is told it.
    pub const fn word(self) -> &'static str {
        match self {
            ClipSound::None => "off",
            ClipSound::Game => "game",
            ClipSound::All => "all",
        }
    }
}
