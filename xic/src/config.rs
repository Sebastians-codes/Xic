//! All settings, as Rust: change and recompile. Features are switched by the
//! `const` bools here.

mod pictures;
mod rules;
mod variables;

use crate::input::bindings::Spawn;
use crate::night::hours::Hours;
use std::time::Duration;

use layout::{MonitorId, Point};

pub use pictures::{
    CAPTURER, CLIP, CLIP_MEGABITS, CLIP_MICROPHONE, CLIP_RATE, CLIP_RATES, CLIP_SECONDS,
    CLIP_SOUND, CLIP_TELLER, CLIP_TRACKS, CLIPS, ClipSound, NAMELESS, POINTER_AREA, POINTER_POINT,
    PORTAL, PORTAL_VARIABLE, RECORD, SCREENCAST, SHOT, SOUND, SOUND_CLIPS, SOUND_MICROPHONE,
};
pub use rules::RULES;
pub use variables::{
    CONNECTOR_VARIABLE, DIRECT_VARIABLE, DRM_DEVICE_VARIABLE, GPU_VARIABLE, LOCK_VARIABLE,
    NESTED_BUS_VARIABLE, NESTED_MOD_VARIABLE, NESTED_VARIABLE, OVERLAY_VARIABLE, PANIC_AFTER,
    PANIC_VARIABLE, RENDERER_VARIABLE, REOPEN_VARIABLE, REOPENED_VARIABLE, SESSION_VARIABLES,
    SOCKET_VARIABLE,
};

/// A monitor's make, model and serial.
pub type Home = (&'static str, &'static str, &'static str);

/// The laptop's panel and the monitor beside it (SPEC.md).
pub const PANEL: Home = ("AU Optronics", "0xC1A5", "0x0000C1A5");
pub const ASUS: Home = ("Ancor Communications Inc", "ASUS VG278HV", "F9LMTF146155");

/// The declared workspaces, in `Mod+1..0` order, each with the monitor it
/// belongs to.
pub const WORKSPACES: [(&str, Home); 10] = [
    ("1", PANEL),
    ("2", PANEL),
    ("3", PANEL),
    ("4", PANEL),
    ("5", PANEL),
    ("6", ASUS),
    ("7", ASUS),
    ("8", ASUS),
    ("9", ASUS),
    ("10", ASUS),
];

/// Where SPEC.md's monitors lie among all, in logical pixels: the panel to the
/// right of the one beside it.
pub const PLACES: [(Home, (i32, i32)); 2] = [(PANEL, (1706, -1100)), (ASUS, (-214, -1100))];

/// The scale of each of these monitors, in 120ths, and the one the places
/// above are meant for, on whatever port they are; others start at 1.
/// `xic set scale` changes either until xic ends.
pub const SCALES: [(Home, u32); 2] = [(PANEL, 120), (ASUS, 120)];

/// The identity of the monitor `home` names.
pub fn identity((make, model, serial): Home) -> MonitorId {
    MonitorId::new(make, model, serial)
}

/// Whether `id` is the monitor `home` names.
fn is(home: Home, id: &MonitorId) -> bool {
    identity(home) == *id
}

/// The scale the config gives the monitor of this identity, if it does.
pub fn scale(id: &MonitorId) -> Option<u32> {
    let found = SCALES.iter().find(|s| is(s.0, id));
    found.map(|s| s.1)
}

/// Where the monitor of this identity lies, if the config says.
pub fn place(id: &MonitorId) -> Option<Point> {
    let found = PLACES.iter().find(|p| is(p.0, id))?;
    Some(Point {
        x: found.1.0,
        y: found.1.1,
    })
}

/// Hosts the workspaces whose own monitor is missing, if it is there; else
/// the first monitor does. `xic set primary` names another.
pub const PRIMARY: Home = PANEL;

/// The nested window's size when the host leaves it to us.
pub const NESTED_SIZE: (i32, i32) = (1280, 800);

/// The overlay: outlines around what was redrawn, and a panel with the
/// frame's CPU time in microseconds.
pub const OVERLAY_DAMAGE: u32 = 0xff_00ff;
pub const OVERLAY_OUTLINE: i32 = 2;
pub const OVERLAY_PANEL: u32 = 0x00_0000;
pub const OVERLAY_TEXT: u32 = 0x00_ff66;

/// The nominal size of cursors at scale 1, unless `XCURSOR_SIZE` says.
pub const CURSOR_SIZE: u32 = 24;

/// `XIC_RECORD=file` writes every input of the run there, for `xic replay`.
pub const RECORD_VARIABLE: &str = "XIC_RECORD";

/// Whether the loop asks to run ahead of normal processes, so that a busy
/// machine does not make frames and input late; `XIC_PRIORITY=off` keeps one
/// run from asking.
pub const RAISED_PRIORITY: bool = true;
pub const PRIORITY_VARIABLE: &str = "XIC_PRIORITY";
/// Its nice value: far ahead of builds, even ones a shell was raised for, and
/// beside the games ananicy raises.
pub const NICE: i32 = -11;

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

/// What the program binds of SPEC.md run.
pub fn command(spawn: Spawn) -> &'static [&'static str] {
    match spawn {
        // hyq, installed for the user alone. When it is missing or gives up
        // at once ghostty takes its place, and foot that one's: a way in is
        // always left. ghostty must not hand the window to an instance
        // running on the host.
        Spawn::Terminal => &[
            "sh",
            "-c",
            "PATH=$PATH:$HOME/.local/bin; \
             tried() { start=$(date +%s); \"$@\" && exit; \
             [ $(($(date +%s) - start)) -lt 5 ] || exit; }; \
             tried hyq; tried ghostty --gtk-single-instance=false; exec foot",
        ],
        Spawn::Launcher => xiq!("launcher toggle"),
        Spawn::PowerMenu => xiq!("launcher power"),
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

/// A script xic runs, as `sh FILE ready`, once it serves clients and X11: how
/// the session's environment reaches systemd and D-Bus
/// (`scripts/xic-environment.sh`). Nothing xic starts inherits it.
pub const ON_READY_VARIABLE: &str = "XIC_ON_READY";

/// The environment of the programs we start (SPEC.md, Session).
pub const ENVIRONMENT: [(&str, &str); 4] = [
    ("XDG_CURRENT_DESKTOP", "xic:GNOME"),
    ("QT_QPA_PLATFORMTHEME", "kde"),
    ("QT_WAYLAND_DISABLE_WINDOWDECORATION", "1"),
    // For whatever opens a terminal itself.
    ("TERMINAL", "hyq"),
];

/// When a display that can lets its refresh rate follow the pictures shown on
/// it (VRR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vrr {
    Off,
    /// While a client's fullscreen window covers the monitor: the desktop
    /// keeps its fixed rate, which does not flicker.
    OnDemand,
    Always,
}
pub const VRR: Vrr = Vrr::OnDemand;
/// Whether a fullscreen client scanned out may have its frames shown at once,
/// tearing, as it asks (`wp_tearing_control_v1`).
pub const TEARING: bool = true;
/// Whether a fullscreen client scanned out that draws more frames than the
/// display shows has the newest one shown, taken just before each refresh,
/// rather than the one it had right after the last.
pub const NEWEST: bool = true;

/// Colours, `0xRRGGBB`.
pub const BACKGROUND: u32 = 0x1d_1f21;
/// Behind a fullscreen client's window, where it draws nothing or lets through.
pub const WINDOW_BACKGROUND: u32 = 0x00_0000;
pub const WORKSPACE_NUMBER: u32 = 0x37_3b41;
pub const WINDOW_NUMBER: u32 = 0x1d_1f21;
pub const FOCUS_RING: u32 = 0xff_ffff;
pub const FOCUS_RING_WIDTH: i32 = 3;
/// Around a client's window, in the gap.
pub const CLIENT_RING_WIDTH: i32 = 2;
/// The ring's second colour: the gradient runs from `FOCUS_RING` to it, along
/// `RING_ANGLE` degrees (0 is left to right, 90 top to bottom). The same colour
/// twice is a flat ring.
pub const FOCUS_RING_END: u32 = FOCUS_RING;
pub const RING_ANGLE: i32 = 135;
/// Above 0 and at most 1.
pub const RING_OPACITY: f32 = 1.0;
/// How long a ring and a shadow take to move to the newly focused window.
pub const FOCUS_FADE_MS: u64 = 150;
/// The soft shadow around windows: how far its edge is spread, how far it
/// hangs below them, and how dark it is under the focused window and others.
pub const SHADOW: bool = false;
pub const SHADOW_RADIUS: i32 = 24;
pub const SHADOW_OFFSET: i32 = 6;
pub const SHADOW_COLOUR: u32 = 0x00_0000;
pub const SHADOW_STRENGTH: f32 = 0.45;
pub const SHADOW_INACTIVE: f32 = 0.25;
/// How much darker a floating window's shadow is than a tile's: it lies on
/// other windows, which it has to stand out from.
pub const SHADOW_FLOAT: f32 = 1.5;
/// Of a window's corners, its ring following them, and of a layer surface's;
/// 0 for square ones.
pub const CORNER_RADIUS: i32 = 0;
pub const LAYER_CORNER_RADIUS: i32 = 0;
/// Of the focused window and of the others, above 0 and at most 1.
pub const ACTIVE_OPACITY: f32 = 1.0;
pub const INACTIVE_OPACITY: f32 = 1.0;
/// What the pointer carries to another place is this much of itself: any
/// clearer and its text runs into the text beneath.
pub const CARRIED_OPACITY: f32 = 0.95;
/// The place it would land is tinted this strong in the focus ring's colour,
/// with a line this wide around it.
pub const DROP_HINT_OPACITY: f32 = 0.12;
/// What the overview lays over the wallpaper, a colour and how much of it
/// once all the way open.
pub const OVERVIEW_DIM: (u32, f32) = (0x000000, 0.5);
pub const DROP_HINT_LINE: i32 = 2;
/// Each workspace's panel in the overview, a colour and how much of it; the line
/// around each but the current one's, which is wider and in the ring's colour.
pub const OVERVIEW_BACKDROP: (u32, f32) = (0xffffff, 0.12);
pub const OVERVIEW_BACKDROP_EDGE: (u32, f32) = (0xffffff, 0.22);
pub const OVERVIEW_BACKDROP_RADIUS: i32 = 18;
/// The pinned preview fits a box this share of its monitor's size.
pub const PIN_SHARE: i32 = 5;
pub const PIN_MARGIN: i32 = 16;
/// How often a window that only the pinned preview shows is told to draw.
pub const PIN_EVERY: std::time::Duration = std::time::Duration::from_millis(100);
/// The same for one that is shared or recorded alone and is out of sight: a
/// video call shows no more pictures a second than this.
pub const CAPTURED_EVERY: std::time::Duration = std::time::Duration::from_micros(33_333);
pub const OVERVIEW_BACKDROP_LINE: (i32, i32) = (2, 5);
/// Windows of these apps stay opaque whatever those say (SPEC.md, Look): of
/// the app id, the whole, or what it begins with.
pub const ALWAYS_OPAQUE: [&str; 3] = ["com.mitchellh.ghostty", "flow", "hyq"];
pub const ALWAYS_OPAQUE_FAMILIES: [&str; 3] = ["microsoft-edge", "msedge-", "brave"];

/// The look a run of the xic binary starts with, as settings of `xic set`:
/// the user's niri look, with gaps wide enough to show, corners of windows
/// rounded, those of layer surfaces as their programs draw them (xiq rounds its
/// own, and a wallpaper has none), blur for the surfaces that ask, nothing seen
/// through, and windows that grow in, shrink out and slide to new places. The
/// library itself begins plain (the values above and the layout's own, no
/// animations), so that tests and replays say what they want.
pub const LOOK: [(&str, &str); 11] = [
    ("gaps", "8"),
    ("corner-radius", "20"),
    ("layer-corner-radius", "0"),
    ("blur", "on"),
    ("active-opacity", "1"),
    ("inactive-opacity", "1"),
    ("animations", "on"),
    ("shadow", "on"),
    ("focus-ring", "8fb0e8"),
    ("focus-ring-end", "c4a7e7"),
    ("focus-ring-opacity", "0.9"),
];
/// How long a window takes to grow in or shrink out, in milliseconds.
pub const FADE_MS: u64 = 200;
/// The part of that popups take, which are smaller, and the size they grow
/// from against their own.
pub const POPUP_FADE: f32 = 0.7;
pub const POPUP_SMALLEST: f32 = 0.92;
/// The same of what covers a locked screen, which is the whole of it.
pub const LOCK_FADE: f32 = 1.5;
/// How long the desktop is left on the screen for a locker that has not drawn
/// yet; blank after that.
pub const LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(1000);
/// How long a new X11 window waits before it is taken into the layout: one
/// gone by then never moves the others.
pub const X11_SETTLE: Duration = Duration::from_millis(200);

/// On hardware: how held keys repeat in clients (SPEC.md has none of its
/// own: niri's defaults).
pub const REPEAT_RATE: u32 = 25;
pub const REPEAT_DELAY: Duration = Duration::from_millis(600);
/// How a pointing device's motion becomes the pointer's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Profile {
    /// What the device counted times this factor, however fast: raw.
    Flat(f64),
    /// Faster motion goes further; at a speed from -1 (half) to 1 (half
    /// again).
    Adaptive(f64),
}
/// Of every mouse: a count is a logical pixel.
pub const MOUSE_PROFILE: Profile = Profile::Flat(1.0);
pub const TOUCHPAD_PROFILE: Profile = Profile::Adaptive(0.0);
/// Pixels the strip and the workspaces move for a millimetre three fingers
/// swipe (`xic set swipe-speed`).
pub const SWIPE_PIXELS_PER_MM: f64 = 25.0;
/// Millimetres four fingers go up to open the overview all the way.
pub const OVERVIEW_SWIPE_MM: f64 = 40.0;
/// How far a flick carries: this long at the speed the fingers let go with
/// (`xic set swipe-throw`, in milliseconds).
pub const SWIPE_THROW: std::time::Duration = std::time::Duration::from_millis(300);
/// What a millimetre of a finger on the touchpad is worth before
/// acceleration: in pixels of pointer motion, and of scrolling.
pub const TOUCHPAD_PIXELS_PER_MM: f64 = 8.0;
pub const SCROLL_PIXELS_PER_MM: f64 = 5.0;
/// Two fingers moving down move the content down, as on a phone.
pub const NATURAL_SCROLL: bool = false;
/// The demo windows take these in turn.
pub const DEMO_COLOURS: [u32; 8] = [
    0xcc_6666, 0xb5_bd68, 0xf0_c674, 0x81_a2be, 0xb2_94bb, 0x8a_beb7, 0xde_935f, 0x70_c0b1,
];

/// X11 programs are served by running this beside xic, as an ordinary
/// client of ours; xic holds no X11 code.
pub const XWAYLAND: bool = true;
pub const SATELLITE: &str = "xwayland-satellite";
/// Where X keeps its lock files and sockets.
pub const X_ROOT: &str = "/tmp";

/// Whether surfaces may ask for what lies behind them to be blurred
/// (`ext-background-effect-v1`), and how strong that blur starts.
pub const BACKGROUND_EFFECT: bool = true;
pub const BLUR_PASSES: i32 = 3;
pub const BLUR_OFFSET: i32 = 4;
/// The brightest the blurred picture gets, in percent of white, so that light
/// text on a dark panel over it reads (SPEC.md; xiq's test counts on it).
pub const BLUR_CEILING: i32 = 42;
/// Whether windows, and layer surfaces, are seen through to the wallpaper only.
pub const XRAY: (bool, bool) = (true, false);
/// What the blurred picture's colours are deepened by, and the grain put on
/// it (SPEC.md).
pub const BLUR_SATURATION: f32 = 1.2;
pub const BLUR_NOISE: f32 = 0.03;

/// On a terminal: whether a fullscreen client's buffer that is all of a
/// monitor's picture goes to the display as it is, composing nothing; `xic
/// set direct-scanout` changes it while xic runs.
pub const DIRECT_SCANOUT: bool = true;

/// The night light as xic starts: whether it is on, its colour temperature
/// in kelvin (2500 to 6500, which is neutral), the local times it is warm
/// between (`None`: always), and whether a fullscreen window keeps it. xiq
/// tells xic what was last chosen in its settings, `xic set night-...`
/// changes them while xic runs.
pub const NIGHT_LIGHT: bool = false;
pub const NIGHT_KELVIN: u32 = 4500;
pub const NIGHT_HOURS: Option<Hours> = None;
pub const NIGHT_FULLSCREEN: bool = true;

/// On a terminal: whether the pointer goes on the display's cursor plane,
/// where it has one and the pointer's picture fits it, rather than into the
/// composed picture.
pub const CURSOR_PLANE: bool = true;

/// Whether the pointer goes to the middle of the window a key gave the focus.
pub const CURSOR_FOLLOWS_FOCUS: bool = true;

/// How long the mouse rests before the pointer's picture is taken away.
pub const CURSOR_HIDES_AFTER: Duration = Duration::from_secs(3);

/// On a terminal: whether small surfaces over a fullscreen client that is
/// scanned out, as notifications are, go on the display's overlay plane,
/// where it has one, without the blur behind them: composing them would cost
/// a game a fifth of its frames. Switching direct scanout off ends it too.
pub const OVERLAY_PLANE: bool = true;
/// How large that plane's buffers are, in pixels: what does not fit is
/// composed.
pub const OVERLAY_SIZE: (u32, u32) = (768, 384);

/// The `wl_fixes` global.
pub const FIXES: bool = true;

/// When a privileged program that ended is started again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// Long-running: however it ends.
    Running,
    /// Never.
    Once,
    /// Only while the screen is locked and nobody holds the lock.
    WhileLocked,
}

/// How a privileged program is given its privileges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// A connection made for it alone (`WAYLAND_SOCKET`): all privileged
    /// globals, for it and nothing it starts.
    Handed,
    /// The portal's socket as its `WAYLAND_DISPLAY`: screen capture and the
    /// layer shell, for it and what it starts.
    Listening,
}

/// A program xic starts with privileged globals.
#[derive(Debug)]
pub struct Privileged {
    pub name: &'static str,
    pub argv: &'static [&'static str],
    pub enabled: bool,
    pub keep: Keep,
    pub way: Way,
}

/// xiq is started with the session: its bar and wallpaper.
const XIQ: bool = true;

/// Started with the session.
pub const SESSION: [Privileged; 1] = [Privileged {
    name: "xiq",
    argv: xiq!(""),
    enabled: XIQ,
    keep: Keep::Running,
    way: Way::Handed,
}];

/// How programs reach the compositor xic itself runs under, taken from
/// everything it starts: nothing in xic may drive the host.
pub const HOST_VARIABLES: [&str; 6] = [
    "NIRI_SOCKET",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "HYPRLAND_CMD",
    "SWAYSOCK",
    "I3SOCK",
    "WAYFIRE_SOCKET",
];

/// The shortest idle time a program is told of; shorter ones asked for are
/// raised to it. Anyone may ask, and times near zero would give away the
/// rhythm of typing meant for others.
pub const IDLE_FLOOR: Duration = Duration::from_secs(1);

/// Whether the programs xic starts get its shell protocol (`xic_shell_v1`).
pub const SHELL_PROTOCOL: bool = true;

/// Whether programs xic trusts may capture the screen
/// (`ext-image-copy-capture-v1`), and the portal for it is started.
pub const SCREEN_CAPTURE: bool = true;

/// The clipboard for tools without a window, on trusted sockets only.
pub const DATA_CONTROL: bool = true;

/// Whether xic locks the screen (`ext-session-lock-v1`).
pub const SESSION_LOCK: bool = true;

/// Whether the programs xic starts may place layer surfaces
/// (`zwlr_layer_shell_v1`): bars, wallpapers, launchers, notifications.
pub const LAYER_SHELL: bool = true;

/// Whether the programs xic starts may see and scale the monitor
/// (`zwlr_output_manager_v1`).
pub const OUTPUT_MANAGEMENT: bool = true;

/// Whether they may switch displays off (`zwlr_output_power_manager_v1`), as
/// the shell does with nobody there.
pub const OUTPUT_POWER: bool = true;

/// What a locked screen shows where no lock surface does.
pub const LOCK_BLANK: u32 = 0x00_0000;

/// Started by its bind; should it die with the screen locked, again.
pub const LOCKER: Privileged = Privileged {
    name: "the locker",
    argv: xiq!("lock"),
    enabled: true,
    keep: Keep::WhileLocked,
    way: Way::Handed,
};

/// The locker of a screen covered from the start: the boot lock, which also
/// offers another compositor. The same program as [`LOCKER`] to xic, so no
/// second one starts beside it.
pub const BOOT_LOCKER: Privileged = Privileged {
    name: LOCKER.name,
    argv: xiq!("lock --boot"),
    enabled: true,
    keep: Keep::WhileLocked,
    way: Way::Handed,
};

/// The most unsent bytes a client may let pile up before it is disconnected:
/// every motion of a mouse is sent, so a game that stops reading for a moment
/// under an 8 kHz one must find them waiting (about ten seconds of it). Each
/// client's own, and held only while it lags.
pub const OUTGOING_CAP: usize = 4 * 1024 * 1024;

#[cfg(test)]
mod tests;
