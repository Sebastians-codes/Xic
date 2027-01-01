//! xiq's configuration: everything you would want to tune, in one place.
//!
//! Config is Rust (ARCHITECTURE.md, decided 2026-11-24): type-checked, zero
//! runtime cost — change a value and rebuild. Defaults reproduce the
//! Quickshell notch (dotfiles/quickshell/notch/Notch.qml, vague.nvim
//! palette via Theme.qml).
//!
//! Colors are plain (non-premultiplied) RGBA; the framebuffer premultiplies
//! them at draw time.

use crate::readable;
use crate::ui::render::path::Icon;

/// Plain RGBA (not premultiplied).
pub type Rgba = [u8; 4];

// ------------------------------------------------------------- features --

/// The now-playing droplet + panel (MPRIS over D-Bus).
pub const NOW_PLAYING: bool = true;
/// The calendar droplet (hover the date in the open bar).
pub const CALENDAR: bool = true;

// --------------------------------------------------------------- palette --

pub const BG: Rgba = [0x1c, 0x1c, 0x24, 0xFF]; // Theme.inactiveBg, opaque
pub const FG: Rgba = [0xcd, 0xcd, 0xcd, 0xFF];
pub const ERROR: Rgba = [0xd8, 0x64, 0x7e, 0xFF];
/// The dot that says something is being recorded.
pub const RECORDING: Rgba = [0xe5, 0x3e, 0x3e, 0xFF];
/// Text on a light (FG) fill, e.g. today in the calendar (Theme.bg).
pub const ON_FG: Rgba = [0x14, 0x14, 0x15, 0xFF];
// Translucent whites for dots/tracks (QML rgba(1,1,1,a)).
pub const HOVER: Rgba = [0xff, 0xff, 0xff, 0x73]; // 0.45
/// Art placeholder / seek track (0.16).
pub const TRACK: Rgba = [0xff, 0xff, 0xff, 0x29];
/// Hovered calendar day (0.10).
pub const DAY_HOVER: Rgba = [0xff, 0xff, 0xff, 0x1a];

// ----------------------------------------------------------------- fonts --

/// Monospace candidates (clock, song text, calendar days); first that loads.
pub const MONO_FONTS: [&str; 8] = [
    "/usr/share/fonts/noto/NotoSansMono-Medium.ttf", // Notch.qml uses Font.Medium
    "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
    // Debian / Ubuntu lay fonts out under truetype/
    "/usr/share/fonts/truetype/noto/NotoSansMono-Medium.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
];
/// Proportional candidates (date, panel text).
/// Titles on a video: they have to be read at a glance. (Then as the rest.)
pub const TITLE_FONTS: [&str; 5] = [
    "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
];
pub const SANS_FONTS: [&str; 8] = [
    "/usr/share/fonts/noto/NotoSans-Medium.ttf",
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Medium.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
];
/// For what a family's own font has no glyph of: arrows and signs, Greek to
/// Georgian, then Chinese, Japanese and Korean. Opened when first needed.
pub const FALLBACK_FONTS: [&str; 7] = [
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
];
/// Sizes are em sizes in px, like Qt's `font.pixelSize`.
pub const CLOCK_SIZE: f32 = 21.0;
pub const DATE_SIZE: f32 = 11.0;
pub const DATE_TRACK: f32 = 2.5;
pub const DROP_SIZE: f32 = 13.0;

// -------------------------------------------------------------- geometry --

pub const BAR_H: u32 = 44;
pub const BUMP_H: u32 = 38;
/// Corner radius of the bar and the bump.
pub const WIN_R: u32 = 18;
/// Concave blend where the bump (and droplets) meet the bar.
pub const FILLET: u32 = 12;
/// Concave flare of the bar's ends into the screen top.
pub const SIDE_F: u32 = 12;
/// Horizontal padding inside the bar and the bump.
pub const PAD_H: u32 = 20;
pub const SHADOW_PAD: u32 = 10;
/// barW = min(screen - 20, BAR_W_MAX) * 1.05 (Notch.qml).
pub const BAR_W_MAX: u32 = 1000;

// Workspaces.
pub const WS_H: u32 = 6;
pub const WS_DOT: u32 = 6;
pub const WS_ACTIVE: u32 = 22;
pub const WS_GAP: u32 = 8;

// Right cluster: level bars + system dot.
pub const LVL_W: u32 = 56;
pub const LVL_GAP: u32 = 14;
pub const SYS_DOT: u32 = 12;

// Now-playing droplet (Notch.qml dropH/dropR/dropF/dropPad/dropReserve).
pub const DROP_H: u32 = 32;
pub const DROP_R: u32 = WIN_R;
pub const DROP_F: u32 = FILLET;
pub const DROP_PAD: u32 = 14;
/// Max pill width.
pub const DROP_RESERVE: u32 = 380;

// ------------------------------------------------------------ animation --
// Springs are critically damped (no overshoot); `k` is stiffness — higher
// is faster. Tweens are in seconds.

/// Bar reveal (hover open / collapse).
pub const REVEAL_K: f32 = 260.0;
/// Now-playing droplet rolling out on play / in on pause.
pub const DROP_K: f32 = 200.0;
/// Droplet width following the song text (~180 ms).
pub const DROP_W_K: f32 = 500.0;
/// Droplet panels unrolling (InOutCubic, Droplet.qml).
pub const UNROLL_S: f32 = 0.32;
/// Workspace slot width (OutCubic).
pub const WS_WIDTH_S: f32 = 0.22;
/// Hover tints, level fills, mute color (OutCubic).
pub const FADE_S: f32 = 0.16;
/// Workspace indicator: the edge facing the direction of travel springs
/// with LEAD, the other trails with TRAIL — lower TRAIL = longer stretch.
pub const IND_LEAD_K: f32 = 420.0;
pub const IND_TRAIL_K: f32 = 130.0;

// ---------------------------------------------------------- interaction --

/// A droplet panel stays open this long after the pointer leaves both it
/// and its trigger (Notch.qml npGrace / calGrace).
pub const GRACE_MS: u64 = 800;
/// The bar stays open this long after the pointer leaves it, so crossing
/// between the bar and a panel can't flicker it shut (Notch.qml latchT).
pub const LATCH_MS: u64 = 600;
/// Pixels a press must move before it becomes a slider drag.
pub const DRAG_THRESHOLD: f64 = 4.0;
/// Wheel/touchpad axis units per 5% step (one wheel detent is ~10-15).
pub const SCROLL_STEP: f64 = 10.0;

// ------------------------------------------------------------- launcher --

/// The characters a launcher query matched, where the accent is like the text.
pub const FOUND: Rgba = [0xb4, 0xd4, 0xcf, 0xFF];
/// Web search row: the query is appended URL-encoded.
pub const SEARCH_URL: &str = "https://kagi.com/search?q=";
/// Run under niri before launching an app: shrinks a lone full-width window
/// so the new one opens beside it (dotfiles/niri/autofull.py).
pub const NIRI_LAUNCH_PREP: &str = "$HOME/.config/niri/autofull.py prepare";

use crate::services::compositor::SessionAct;

/// A power/session action (launcher power mode + inline in app search).
pub struct PowerAction {
    pub name: &'static str,
    pub sub: &'static str,
    /// Extra words it matches ("sleep" finds Suspend).
    pub keywords: &'static str,
    /// Shell command under niri / Hyprland.
    pub niri: &'static str,
    pub hyprland: &'static str,
    /// What it is of the session: on xic, asked of the compositor in place of
    /// a command.
    pub session: Option<SessionAct>,
    /// What is open ends with it: a click on its icon asks for another first.
    pub ends: bool,
    pub icon: Icon,
}

/// Those of [`POWER`] with an icon in the machine's popup.
pub const POWER_ICONS: [u8; 4] = [0, 1, 3, 4];

pub const POWER: [PowerAction; 5] = [
    PowerAction {
        name: "Lock",
        sub: "lock the screen",
        keywords: "lock lockscreen screen",
        niri: "$HOME/.config/niri/lock.py",
        hyprland: "$HOME/.config/hypr/lock.sh",
        session: Some(SessionAct::Lock),
        ends: false,
        icon: Icon::Lock,
    },
    PowerAction {
        name: "Logout",
        sub: "end the session",
        keywords: "logout exit signout sign out quit session",
        niri: "niri msg action quit --skip-confirmation",
        hyprland: "hyprctl dispatch 'hl.dsp.exit()'",
        session: Some(SessionAct::Quit),
        ends: true,
        icon: Icon::LogOut,
    },
    PowerAction {
        name: "Suspend",
        sub: "systemctl suspend",
        keywords: "suspend sleep hibernate standby",
        niri: "systemctl suspend",
        hyprland: "systemctl suspend",
        session: None,
        ends: false,
        icon: Icon::Moon,
    },
    PowerAction {
        name: "Reboot",
        sub: "systemctl reboot",
        keywords: "reboot restart",
        niri: "systemctl reboot",
        hyprland: "systemctl reboot",
        session: None,
        ends: true,
        icon: Icon::Restart,
    },
    PowerAction {
        name: "Shutdown",
        sub: "systemctl poweroff",
        keywords: "shutdown poweroff power off halt turn off",
        niri: "systemctl poweroff",
        hyprland: "systemctl poweroff",
        session: None,
        ends: true,
        icon: Icon::Power,
    },
];

// ------------------------------------------------------------ sys panel --

/// Night light: your location, for the night widget's sun and wlsunset's schedule.
pub const NIGHT_LAT: &str = "57.72";
pub const NIGHT_LON: &str = "12.94";
/// The brightness fill while the night light is on (click the brightness
/// level to toggle it).
pub const NIGHT_TINT: Rgba = [0xe8, 0xb0, 0x6a, 0xFF];
/// Temperature slider range (K).
pub const NIGHT_MIN: u32 = 2500;
pub const NIGHT_MAX: u32 = 6500;

// ---------------------------------------------------------------- accent --

/// The accent: what everything that *fills* is drawn in — level bars,
/// rings, graphs, toggles, sliders, highlights, the workspace indicator.
/// Picked from the colour wheel (any widget's menu → Accent colour) or
/// `xiq accent #rrggbb`; text stays `FG`.
static ACCENT_RT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::from_be_bytes(FG));

/// The accent as drawn: frosted (see-through, a touch lighter) when
/// Settings → Theme's "Frosted" has the accents in it.
pub fn accent() -> Rgba {
    let c = accent_solid();
    if frosts_accents() { frosted(c) } else { c }
}

/// Accents are frosted wherever they are: the bar, the panels, the applets
/// and the border, the windows' too. (Frosted contents have them in it.)
pub fn frosts_accents() -> bool {
    frost_accents() || frost_contents()
}

/// The theme's accent itself (never frosted).
pub fn accent_solid() -> Rgba {
    match ACCENT_OVR.load(std::sync::atomic::Ordering::Relaxed) {
        0 => ACCENT_RT.load(std::sync::atomic::Ordering::Relaxed).to_be_bytes(),
        v => v.to_be_bytes(),
    }
}

/// How much of a frosted accent shows (its alpha factor).
pub const FROST_ALPHA: f32 = 0.75;

/// A colour's frosted version: lifted toward white (frosted glass reads
/// light, not darker), partly see-through.
pub fn frosted(c: Rgba) -> Rgba {
    let lift = |v: u8| (v as f32 + (255.0 - v as f32) * 0.32).round() as u8;
    [lift(c[0]), lift(c[1]), lift(c[2]), (c[3] as f32 * FROST_ALPHA).round() as u8]
}

/// Frame-rate cap for xiq's animations and redraws (Settings → Theme):
/// 0 = the display's own rate.
static FPS_CAP: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
pub const FPS_CHOICES: [u16; 5] = [0, 120, 60, 30, 20];

pub fn fps_cap() -> u16 {
    FPS_CAP.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_fps_cap(f: u16) {
    FPS_CAP.store(f, std::sync::atomic::Ordering::Relaxed);
}

/// Dragged applets snap to the edges, the bar and each other (Settings →
/// Theme).
static SNAP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn snap_on() -> bool {
    SNAP.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_snap(on: bool) {
    SNAP.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Frosted contents: text, marks and accents frosted everywhere (whatever
/// the background look).
static FROST_CONTENTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn frost_contents() -> bool {
    FROST_CONTENTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// An applet is being drawn: its text lies on its own card.
static ON_APPLET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Held while an applet is drawn.
pub struct OnApplet;

impl OnApplet {
    pub fn new() -> Self {
        ON_APPLET.store(true, std::sync::atomic::Ordering::Relaxed);
        OnApplet
    }

    /// The card the applet's secondary text lies on, as [`card_alpha`] has
    /// it.
    pub fn on_card(&self, alpha: u8, blurred: bool) {
        APPLET_CARD.store(u16::from(alpha) << 1 | u16::from(blurred), std::sync::atomic::Ordering::Relaxed);
    }
}

/// The card of the applet being drawn: its alpha, and in the lowest bit
/// whether it asks for blur.
static APPLET_CARD: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

impl Drop for OnApplet {
    fn drop(&mut self) {
        APPLET_CARD.store(0, std::sync::atomic::Ordering::Relaxed);
        ON_APPLET.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
pub fn set_frost_contents(on: bool) {
    FROST_CONTENTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

static FROST_ACCENTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn frost_accents() -> bool {
    FROST_ACCENTS.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_frost_accents(on: bool) {
    FROST_ACCENTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Colours taken from the wallpaper, in force while one monitor's surfaces
/// are drawn (0 = none: the theme's own).
static ACCENT_OVR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static SECONDARY_OVR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The secondary was picked by hand: it no longer follows the wallpaper
/// (the accent still does).
static SECONDARY_MANUAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn secondary_manual() -> bool {
    SECONDARY_MANUAL.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_secondary_manual(on: bool) {
    SECONDARY_MANUAL.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Draw with these colours until cleared (`None`). (A hand-picked secondary
/// stays.)
pub fn set_wall_colours(c: Option<accents::Colours>) {
    let (a, s) = c.map_or((0, 0), |c| (u32::from_be_bytes(c.accent).max(1), u32::from_be_bytes(c.track).max(1)));
    accents::put_others(c.map(|c| c.others));
    let s = if secondary_manual() { 0 } else { s };
    ACCENT_OVR.store(a, std::sync::atomic::Ordering::Relaxed);
    SECONDARY_OVR.store(s, std::sync::atomic::Ordering::Relaxed);
}

/// The theme's own secondary (what wallpaper colours keep the alpha of).
pub fn theme_track() -> Rgba {
    SECONDARY_RT.load(std::sync::atomic::Ordering::Relaxed).to_be_bytes()
}

/// (The accent is always opaque — see-through is the frosted look's job.)
pub fn set_accent(c: Rgba) {
    ACCENT_RT.store(u32::from_be_bytes([c[0], c[1], c[2], 255]), std::sync::atomic::Ordering::Relaxed);
}

static SECONDARY_RT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::from_be_bytes(TRACK));
static FG_RT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::from_be_bytes(FG));
static BG_RT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::from_be_bytes(BG));

/// The secondary colour: tracks — the unfilled part of every level, ring,
/// slider and toggle (alpha included).
pub fn track() -> Rgba {
    match SECONDARY_OVR.load(std::sync::atomic::Ordering::Relaxed) {
        0 => SECONDARY_RT.load(std::sync::atomic::Ordering::Relaxed).to_be_bytes(),
        v => v.to_be_bytes(),
    }
}

/// The background of the bar, panels, widgets and menus (alpha included:
/// below 255 they're translucent).
pub fn bg() -> Rgba {
    BG_RT.load(std::sync::atomic::Ordering::Relaxed).to_be_bytes()
}

/// Text (alpha included).
/// The text colour as drawn (frosted with Settings → Theme's "Frosted
/// contents").
pub fn fg() -> Rgba {
    frost_if(fg_raw())
}

fn fg_raw() -> Rgba {
    FG_RT.load(std::sync::atomic::Ordering::Relaxed).to_be_bytes()
}

/// `c` frosted when "Frosted contents" is on.
fn frost_if(c: Rgba) -> Rgba {
    if frost_contents() { frosted(c) } else { c }
}

/// (Tints keep the plain text colour: they're surfaces, not contents.)
fn fg_alpha(f: f32) -> Rgba {
    let c = fg_raw();
    [c[0], c[1], c[2], (c[3] as f32 * f) as u8]
}

/// How much of the text colour secondary text has, and has where the blur's
/// frost thinned the background under it.
pub const MUTED: f32 = 0.42;
pub const MUTED_FROSTED: f32 = 0.62;

/// Secondary text (labels, values, inactive items): the text colour, dimmed,
/// but no more than leaves it readable on a see-through background.
pub fn dim() -> Rgba {
    let base = if blur_thins() { MUTED_FROSTED } else { MUTED };
    let (alpha, blurred) = text_ground();
    frost_if(fg_alpha(readable::dim_share(bg(), alpha, fg(), brightest(blurred), base)))
}

/// What text is being drawn on: its alpha, and whether it asks for blur. An
/// applet's card while one is drawn, else the bar family's background.
fn text_ground() -> (u8, bool) {
    if ON_APPLET.load(std::sync::atomic::Ordering::Relaxed) {
        let card = APPLET_CARD.load(std::sync::atomic::Ordering::Relaxed);
        ((card >> 1) as u8, card & 1 == 1)
    } else {
        (menu_bg()[3], shell_blurred())
    }
}

fn ink(colour: Rgba, least: f32) -> Rgba {
    let (alpha, blurred) = text_ground();
    readable::ink(bg(), alpha, fg(), colour, brightest(blurred), least)
}

/// [`ERROR`] as main text: a destructive choice, a critical notification.
pub fn error_ink() -> Rgba {
    ink(ERROR, readable::MAIN)
}

/// A coloured word of secondary text, readable where it lies.
pub fn quiet_ink(colour: Rgba) -> Rgba {
    ink(colour, readable::SECONDARY)
}

/// `colour` as text on `fills` lying on the panel, bottom first: a track, a
/// field, a tint on a tint.
fn on(fills: &[Rgba], colour: Rgba, least: f32) -> Rgba {
    let (alpha, blurred) = text_ground();
    readable::lift(bg(), alpha, fg(), &[fills], colour, brightest(blurred), least)
}

/// Main text on `fills` ([`on`]).
pub fn fg_on(fills: &[Rgba]) -> Rgba {
    on(fills, fg(), readable::MAIN)
}

/// Secondary text on `fills`.
pub fn dim_on(fills: &[Rgba]) -> Rgba {
    on(fills, dim(), readable::SECONDARY)
}

/// Small, thin secondary text on `fills`: a little more margin.
pub fn small_on(fills: &[Rgba]) -> Rgba {
    on(fills, dim(), readable::SMALL)
}

/// Small, thin main text on `fills`, with the same margin.
pub fn small_fg_on(fills: &[Rgba]) -> Rgba {
    on(fills, fg(), readable::SMALL_MAIN)
}

/// A coloured word of secondary text on `fills`.
pub fn quiet_on(fills: &[Rgba], colour: Rgba) -> Rgba {
    on(fills, colour, readable::SECONDARY)
}

/// Inactive dots (unselected rows, idle workspaces).
pub fn dot() -> Rgba {
    frost_if(fg_alpha(0.25))
}

/// Hover / selection / input-field tints, from the text colour.
pub fn hover_tint() -> Rgba {
    fg_alpha(0.08)
}

/// A button under the pointer, over a `sel_tint` resting fill.
pub fn press_tint() -> Rgba {
    fg_alpha(0.16)
}

pub fn sel_tint() -> Rgba {
    fg_alpha(0.06)
}

pub fn field_tint() -> Rgba {
    fg_alpha(0.10)
}

/// Looks to choose from, in the order they are shown.
pub trait Look: Copy + PartialEq + Default + 'static {
    const ALL: &'static [Self];
    /// What it is called, and saved as.
    fn name(self) -> &'static str;

    fn read(v: &serde_json::Value) -> Self {
        Self::ALL.iter().copied().find(|l| v == l.name()).unwrap_or_default()
    }
}

/// The four theme roles the picker edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Primary,
    Secondary,
    Background,
    Text,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::Primary, Role::Secondary, Role::Background, Role::Text];

    pub fn get(self) -> Rgba {
        match self {
            // (The chosen colours, never the frosted ones they're drawn
            // with: saving those compounded the frosting at every save.)
            Role::Primary => accent_solid(),
            Role::Secondary => track(),
            Role::Background => bg(),
            Role::Text => fg_raw(),
        }
    }

    /// Set the colour (alpha included; the primary is always opaque).
    pub fn set(self, c: Rgba) {
        let v = u32::from_be_bytes(c);
        match self {
            Role::Primary => set_accent(c),
            Role::Secondary => SECONDARY_RT.store(v, std::sync::atomic::Ordering::Relaxed),
            Role::Background => BG_RT.store(v, std::sync::atomic::Ordering::Relaxed),
            Role::Text => FG_RT.store(v, std::sync::atomic::Ordering::Relaxed),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Role::Primary => "accent",
            Role::Secondary => "secondary",
            Role::Background => "background",
            Role::Text => "text",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Primary => "primary",
            Role::Secondary => "secondary",
            Role::Background => "bg",
            Role::Text => "text",
        }
    }
}

/// Text on an accent-filled background: near-black on light accents,
/// near-white on dark ones (never the theme's text colour, which may be
/// dark too).
pub fn on_accent() -> Rgba {
    on_fill(accent())
}

fn on_fill([r, g, b, _]: Rgba) -> Rgba {
    let lum = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
    if lum > 140.0 { ON_FG } else { [0xf2, 0xf2, 0xf2, 0xFF] }
}

/// `c` blended over the background: for anything drawn *on top of* another
/// shape (a knob over its track, a fill over a track), so translucent theme
/// colours don't stack into a muddy see-through.
pub fn solid(c: Rgba) -> Rgba {
    let b = bg();
    let a = c[3] as f32 / 255.0;
    let mixc = |i: usize| (c[i] as f32 * a + b[i] as f32 * (1.0 - a)).round() as u8;
    let out_a = (c[3] as f32 + b[3] as f32 * (1.0 - a)).round().min(255.0) as u8;
    [mixc(0), mixc(1), mixc(2), out_a]
}

/// HSV (hue 0..1 from red, saturation, value) -> RGB.
pub fn hsv(h: f32, s: f32, v: f32) -> Rgba {
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    let to = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to(r), to(g), to(b), 0xFF]
}

/// RGB -> HSV (inverse of [`hsv`]).
pub fn to_hsv(c: Rgba) -> (f32, f32, f32) {
    let [r, g, b] = [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0];
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// The bar's background look (bar, its panels, the launcher): 0 card,
/// 1 glass, 2 clear, 3 frosted — the same choices widgets have.
static BAR_LOOK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn bar_look() -> u8 {
    match BAR_LOOK_OVR.load(std::sync::atomic::Ordering::Relaxed) {
        255 => BAR_LOOK.load(std::sync::atomic::Ordering::Relaxed),
        l => l,
    }
}

/// One monitor's own look, in force while its surfaces are drawn (255 =
/// none: the shared one).
static BAR_LOOK_OVR: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);

pub fn set_monitor_look(l: Option<u8>) {
    BAR_LOOK_OVR.store(l.map_or(255, |l| l.min(3)), std::sync::atomic::Ordering::Relaxed);
}

pub fn set_bar_look(l: u8) {
    BAR_LOOK.store(l.min(3), std::sync::atomic::Ordering::Relaxed);
}

pub mod accents;
pub use accents::{level, mark, on_level, on_mark};
pub mod border;

/// Drop shadows under xiq's own surfaces.
static SHADOWS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn shadows() -> bool {
    SHADOWS.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_shadows(on: bool) {
    SHADOWS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// How xiq's own surfaces are decorated (Settings → Theme).
pub fn chrome_deco() -> crate::ui::render::deco::Deco {
    // (The glass rim comes with the Frosted look.)
    crate::ui::render::deco::Deco { line: border::line(), shadow: shadows(), sheen: bar_look() == 3 }
}

/// Frost where the compositor blurs (Settings → Theme).
static FROST_BLUR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn frost_on_blur() -> bool {
    FROST_BLUR.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_frost_on_blur(on: bool) {
    FROST_BLUR.store(on, std::sync::atomic::Ordering::Relaxed);
}

thread_local! {
    /// Whether the compositor offers blur, as the thread that talks to it
    /// and draws has heard.
    static BLUR_OFFERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn set_blur_offered(offered: bool) {
    BLUR_OFFERED.set(offered);
}

thread_local! {
    /// The brightest xic lets its blurred backdrop get (1 is white, and what
    /// any other compositor does).
    static BLUR_CEILING: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}

pub fn blur_ceiling() -> f32 {
    BLUR_CEILING.get()
}
pub fn set_blur_ceiling(ceiling: f32) {
    BLUR_CEILING.set(ceiling);
}

/// The brightest that can lie behind a surface which asks for blur or not.
fn brightest(blurred: bool) -> f32 {
    if blurred && BLUR_OFFERED.get() { BLUR_CEILING.get() } else { 1.0 }
}

/// The bar family asks for blur behind it: its background is see-through, by
/// the theme, by the Frosted look or for the blur.
pub fn shell_blurred() -> bool {
    bg()[3] < 250 || bar_look() == 3 || blur_frosting()
}

/// The most a background that is frosted for the blur covers of what is
/// behind it (its alpha): see-through enough for the blur to show, and dark
/// (or light) enough for the theme's text.
pub const BLUR_ALPHA: u8 = 217;

/// The alpha of a background of this look and alpha: while `frosting` (the
/// setting on and blur offered), no more than [`BLUR_ALPHA`]. The clear look
/// has no background to see through.
pub fn blurred_alpha(look: u8, alpha: u8, frosting: bool) -> u8 {
    if frosting && look != 2 { alpha.min(BLUR_ALPHA) } else { alpha }
}

/// The bar family is frosted because the compositor blurs.
pub fn blur_frosting() -> bool {
    frost_on_blur() && BLUR_OFFERED.get() && bar_look() != 2
}

/// The theme background's alpha through the bar's look.
fn look_alpha() -> u8 {
    through_look(bar_look(), bg()[3])
}

/// The background looks that thin the theme's background (Card, 0, does not).
pub const LOOK_GLASS: u8 = 1;
pub const LOOK_CLEAR: u8 = 2;
/// Translucent card with the compositor blurring what's behind it.
pub const LOOK_FROST: u8 = 3;

/// A background's `alpha` through a look: glass thins it, the Frosted look
/// more (the blur does the work), clear takes it away.
fn through_look(look: u8, alpha: u8) -> u8 {
    match look {
        LOOK_GLASS => (f32::from(alpha) * 0.62) as u8,
        LOOK_CLEAR => 0,
        LOOK_FROST => (f32::from(alpha) * 0.45) as u8,
        _ => alpha,
    }
}

/// The blur's frost makes the bar family's background thinner than the theme
/// and look have it. Not under an applet, which is not of that family.
fn blur_thins() -> bool {
    blur_frosting() && look_alpha() > BLUR_ALPHA && !ON_APPLET.load(std::sync::atomic::Ordering::Relaxed)
}

/// The background the bar family is drawn with: the theme background
/// through the bar's look, see-through where the compositor blurs, and never
/// so much that its text can't be read ([`readable::cover`]).
pub fn bar_bg() -> Rgba {
    let mut c = bg();
    c[3] = readable::cover(c, blurred_alpha(bar_look(), look_alpha(), blur_frosting()), fg(), brightest(shell_blurred()));
    c
}

/// The alpha of an applet's card of this look, `alpha` being the theme's.
pub fn card_alpha(look: u8, alpha: u8, blurred: bool) -> u8 {
    readable::cover(bg(), through_look(look, alpha), fg(), brightest(blurred))
}

/// Menus (tray, bar, widget, picker) wear the bar's look — but a menu with
/// no background at all would be unreadable, so "clear" keeps some.
pub fn menu_bg() -> Rgba {
    let mut c = bar_bg();
    if bar_look() == 2 {
        c[3] = readable::cover(c, (bg()[3] as f32 * 0.75) as u8, fg(), brightest(shell_blurred()));
    }
    c
}

// ------------------------------------------------------------ wallpaper --

/// xiq draws the wallpaper under niri (Hyprland keeps hyprpaper).
pub const WALLPAPER: bool = true;
/// Where wallpapers are looked for (relative to $HOME) to begin with: the first
/// with images. Another folder is chosen in the settings.
pub const WALLPAPER_DIRS: [&str; 3] = [".config/fedup/dotfiles/hypr/wallpapers", "Pictures/Wallpapers", "Pictures"];

/// xiq's own things the launcher finds by name (ranked with your apps).
pub struct XiqAction {
    pub name: &'static str,
    pub sub: &'static str,
    pub keywords: &'static str,
    pub cmd: &'static str,
    pub icon: Icon,
}

pub const ACTIONS: [XiqAction; 9] = [
    XiqAction {
        name: "Workspaces applet",
        sub: "this monitor's workspaces on the desktop",
        keywords: "workspaces applet widget desktop overview",
        cmd: "$HOME/.local/bin/xiq applet workspaces",
        icon: Icon::Grid,
    },
    XiqAction {
        name: "Settings",
        sub: "interface scale per monitor, dock, look",
        keywords: "settings preferences config scale display monitor dock look theme",
        cmd: "$HOME/.local/bin/xiq settings",
        icon: Icon::Gear,
    },
    XiqAction {
        name: "Dock",
        sub: "show or hide the dock",
        keywords: "dock taskbar apps pinned toggle panel",
        cmd: "$HOME/.local/bin/xiq dock toggle",
        icon: Icon::Dock,
    },
    XiqAction {
        name: "Backdrop",
        sub: "a background to group applets on",
        keywords: "backdrop background card group cluster widget panel",
        cmd: "$HOME/.local/bin/xiq backdrop",
        icon: Icon::Backdrop,
    },
    XiqAction {
        name: "Wallpapers",
        sub: "pick a wallpaper",
        keywords: "wallpaper background desktop picker carousel image",
        cmd: "$HOME/.local/bin/xiq wallpaper picker",
        icon: Icon::Picture,
    },
    XiqAction {
        name: "xlip",
        sub: "clips of your games: watch, cut, share",
        keywords: "xlip clip clips video record recording replay game gallery editor share discord medal shadowplay",
        cmd: "$HOME/.local/bin/xiq xlip",
        icon: Icon::Film,
    },
    XiqAction {
        name: "xsboard",
        sub: "sounds on keys, heard through your microphone",
        keywords: "xsboard soundboard sound board audio microphone mic voice discord meme effects keys play",
        cmd: "$HOME/.local/bin/xiq xsboard",
        icon: Icon::Speaker,
    },
    XiqAction {
        name: "Next wallpaper",
        sub: "switch to another wallpaper",
        keywords: "wallpaper background next shuffle change",
        cmd: "$HOME/.local/bin/xiq wallpaper next",
        icon: Icon::Next,
    },
    XiqAction {
        name: "Night light",
        sub: "toggle the warm screen filter",
        keywords: "night light nightlight warm blue filter wlsunset",
        cmd: "$HOME/.local/bin/xiq night toggle",
        icon: Icon::Moon,
    },
];

#[cfg(test)]
mod frost_tests {
    use super::*;

    #[test]
    fn only_a_background_more_solid_than_the_blur_needs_is_thinned() {
        for look in [0, 1, 3] {
            assert_eq!(blurred_alpha(look, 255, true), BLUR_ALPHA, "{look}");
            assert_eq!(blurred_alpha(look, 90, true), 90, "already thinner");
            assert_eq!(blurred_alpha(look, 255, false), 255, "no blur, or off");
        }
        assert_eq!(blurred_alpha(2, 255, true), 255, "the clear look is left");
    }

    /// WCAG's relative luminance.
    fn luminance(c: [f32; 3]) -> f32 {
        let linear = |v: f32| {
            let v = v / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
    }

    /// The contrast of `text` shown `strength` strong on a background of
    /// alpha `cover`, over a white window.
    fn contrast_over_white(cover: u8, strength: f32) -> f32 {
        let a = f32::from(cover) / 255.0;
        let behind = [0, 1, 2].map(|i| f32::from(BG[i]) * a + 255.0 * (1.0 - a));
        let text = [0, 1, 2].map(|i| f32::from(FG[i]) * strength + behind[i] * (1.0 - strength));
        (luminance(text) + 0.05) / (luminance(behind) + 0.05)
    }

    #[test]
    fn the_default_text_stays_readable_over_a_white_window() {
        let primary = contrast_over_white(BLUR_ALPHA, 1.0);
        assert!(primary >= 6.5, "{primary}");
        // Secondary text: no fainter than on the solid background.
        let muted = contrast_over_white(BLUR_ALPHA, MUTED_FROSTED);
        let solid = contrast_over_white(255, MUTED);
        assert!(muted >= 3.5 && muted > solid, "{muted} {solid}");
    }
}
