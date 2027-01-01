//! The bar's data model: what to display, decoupled from how it's drawn.
//!
//! This layer is pure and fully testable — no Wayland, no pixels. It knows
//! when content actually changed so the renderer can redraw only when needed.
//! Workspaces/title arrive live from the compositor backend; volume and
//! brightness from `services` (polled, and set optimistically on input).

use crate::services::compositor::CompState;
use crate::services::NowPlaying;

/// Something on the bar the pointer can act on. Attached to scene panels as
/// a tag; layout reports where each one ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The red dot and time beside the clock: click ends the recording.
    Recording,
    /// A workspace dot (compositor workspace id): click focuses it.
    Workspace(i64),
    /// The bar's icon of the launcher: click opens or closes that.
    Launcher,
    /// The bar's heart: click opens pulse, or goes to one that is open.
    Pulse,
    /// Whether windows float or are tiled on this workspace: click changes it.
    NewWindows,
    /// Volume level: drag sets, click toggles mute, wheel nudges.
    Volume,
    /// Brightness level: drag sets, click toggles night light, wheel nudges.
    Brightness,
    /// Now-playing panel: seek bar (press/drag seeks).
    Seek,
    Prev,
    PlayPause,
    Next,
    /// The date in the bar, and the clock in a classic one: hovering it opens
    /// the calendar.
    Date,
    Time,
    /// The clock bump: click to detach the clock onto the desktop.
    Clock,
    /// Calendar: previous / next month, and a day cell (grid index 0..42).
    CalPrev,
    CalNext,
    CalDay(u8),
    /// A launcher result row (index into its rows).
    LauncherRow(u16),
    /// An icon on the bar: hovering it opens its popup, a click keeps that open.
    Open(crate::bar::parts::Part),
    /// Sys panel: fedup's updates pill (opens `fedup update` in a terminal).
    SysUpdates,
    /// Sys panel: Wi-Fi radio toggle, and a network row (index).
    SysWifi,
    SysNet(u8),
    /// Sys panel: the next few networks.
    SysMoreNets,
    /// Sys panel: the network whose password is asked for (back to the
    /// others), and what connects to it.
    SysNetBack,
    SysNetJoin,
    /// Sys panel: a VPN row (click brings it up / down).
    SysVpn(u8),
    /// Sys panel: Bluetooth power toggle, and a paired device row.
    SysBt,
    SysBtDev(u8),
    /// Sys panel: searching for new Bluetooth devices, a found one, the next
    /// few, and the one that is being paired (back to the others).
    SysBtSearch,
    SysBtFound(u8),
    SysBtMore,
    SysBtBack,
    /// Sys panel: yes and no to the code of a device that is being paired.
    SysBtYes,
    SysBtNo,
    /// Sound popup: the volume, and the speaker that mutes.
    SysVolume,
    SysMute,
    /// Sound popup: audio output / input rows (click makes it the default).
    SysSink(u8),
    SysSource(u8),
    /// Sys panel: night light toggle and temperature slider.
    SysNight,
    SysNightSlider,
    /// Sys panel: power profile pill (index into `syspanel::PROFILES`).
    SysProfile(u8),
    /// The machine's popup: lock, log out and so on (index into `config::POWER`).
    SysPower(u8),
    /// A row of a widget's right-click menu.
    MenuRow(u8),
    /// The accent picker: wheel, brightness slider, a preset swatch.
    PickWheel,
    PickValue,
    PickSwatch(u8),
    /// The picker: which colour (primary / secondary / background / text),
    /// and its alpha.
    PickRole(u8),
    PickAlpha,
    /// The wallpaper carousel: a thumbnail, auto-rotate, interval, shuffle.
    WallThumb(u16),
    /// A dock icon.
    DockItem(u8),
    /// The preview of a window of its app, and what closes that window.
    Preview(u8),
    PreviewClose(u8),
    /// A control on the settings panel (`settings::Act` code).
    Setting(u8, u8, u8),
    WallAuto,
    WallInterval(u8),
    WallShuffle,
    /// How a wallpaper comes to the screen: the next way.
    WallArrival,
    /// Each monitor its own wallpaper.
    WallPerMonitor,
    /// Accent colours from the wallpaper.
    WallColours,
    /// Choose accent candidate k for the selected wallpaper.
    WallAccent(u8),
    /// Colour picker: the kth accent from this monitor's wallpaper.
    PickWall(u8),
    /// xlip's clips and its editor.
    Clip(ClipAct),
    /// The soundboard.
    Board(BoardAct),
    /// The sound popup's equalizer.
    Eq(EqAct),
    /// A notification card (index into its monitor's stack).
    Notif(u8),
    /// Button b of notification card k (as `Notif`).
    NotifAction(u8, u8),
    /// A tray icon (index into the visible tray items).
    Tray(u8),
    /// Background of a sys panel section: click detaches it as a widget.
    SysSection(crate::widgets::W),
}

impl From<ClipAct> for Target {
    fn from(act: ClipAct) -> Self {
        Target::Clip(act)
    }
}

impl From<BoardAct> for Target {
    fn from(act: BoardAct) -> Self {
        Target::Board(act)
    }
}

impl From<EqAct> for Target {
    fn from(act: EqAct) -> Self {
        Target::Eq(act)
    }
}

/// What can be pressed of the equalizer, whose curves go by their numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EqAct {
    /// Whether the output is played through its curve.
    On,
    /// It is played through that one.
    Pick(u32),
    /// The next few of them.
    More,
    /// The chosen one is changed, or a new one drawn.
    Edit,
    New,
    /// Of the one that is changed: its name, its bands on the graph, how wide
    /// the one picked is, and all of them flat.
    Name,
    Graph,
    Width,
    Flat,
    Delete,
    Done,
}

/// What can be pressed on the soundboard, whose sounds go by their numbers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BoardAct {
    /// Everyone hears a sound, or no longer.
    Play(u32),
    /// It is shown beside the others.
    Pick(u32),
    StopAll,
    /// Whether the keys play them.
    Keys,
    /// How loud all are for the others, and for the user.
    Others,
    Own,
    /// The key that stops them all, and to have none.
    StopKey,
    NoStopKey,
    /// Files to take a sound from, and what is in the `k`th.
    Add,
    NoAdding,
    Listen(u16),
    Take(u16),
    /// Of the sound shown: its name, its key, how loud it is.
    Name,
    Key,
    NoKey,
    Volume,
    /// What it looks like: from there the user alone hears it.
    Wave,
    Start,
    End,
    Again(u8),
    /// Only the user hears it.
    Alone,
    Delete,
    Yes,
    No,
}

/// What a lane of xlip's timeline has on it: parts in which the picture is
/// closer, what is written on it, or music.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClipLane {
    Texts,
    Zooms,
    Songs,
}

/// The keys of xic's that are chosen in xlip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKey {
    Clip,
    Record,
    Sound,
}

impl ClipKey {
    /// What xic calls it.
    pub fn setting(self) -> &'static str {
        match self {
            ClipKey::Clip => "clip-key",
            ClipKey::Record => "record-key",
            ClipKey::Sound => "sound-key",
        }
    }
}

/// What can be pressed in xlip. A `bool` is one step up, or down.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClipAct {
    /// A clip in the row.
    Card(u16),
    Player,
    /// Where the clip starts and ends, on the strip.
    Start,
    End,
    Strip,
    /// What one of its parts is held by, to be put somewhere else.
    Piece(u8),
    /// A part cut out: picked, or put back; and where it starts or ends.
    PickCut(u8),
    PutBack(u8),
    CutEdge(u8, bool),
    /// The line where two parts meet with nothing missing: pulled, there is.
    Seam(u8),
    /// How long the two sides of a cut are seen together: the knob between
    /// them, and where that begins or ends.
    Meet(u8),
    MeetEnd(u8, bool),
    /// How long the clip takes to come out of black, or to go into it, by its
    /// corner.
    Opening(bool),
    /// How the two sides of it meet, one of `join::WAYS`, and for how long.
    Way(u8),
    Takes(bool),
    /// How long the clip takes to come out of black, and to go into it.
    Opens(bool),
    Closes(bool),
    CutOut,
    /// Two parts of one where it is looked at, or one again.
    Split,
    /// Everything as it was saved.
    Reset,
    /// The last change taken back, or done again.
    Undo,
    Redo,
    /// The times above the strip: goes there.
    Ruler,
    /// Nothing is heard in the part marked, or all again.
    Hush,
    Speed(u8),
    /// 0: the clip's own, else one of `edit::HEIGHTS`.
    Height(u8),
    Rate(u8),
    /// 0: the best, else one of `view::SIZES`.
    Size(u8),
    /// The exact file size a little larger or smaller, or to be typed.
    Exact(bool),
    TypeSize,
    Bits(bool),
    /// How large the copy is to be is shown, or no longer.
    Share,
    Copy,
    Make,
    /// Only what is heard, of what is picked or of all, on the soundboard.
    Board,
    Stop,
    Star,
    Rename,
    Delete,
    /// The answer to what is asked.
    Yes,
    No,
    Record,
    /// One of the keys that save and record.
    Key(ClipKey),
    /// Records something, or ends that.
    RecordNow,
    Seconds(bool),
    Quality(bool),
    Days(bool),
    Gigabytes(bool),
    /// Pictures a second that are recorded: one of `view::SMOOTH`.
    Smooth(u8),
    /// Whose sound is recorded: one of `view::SOUNDS`.
    Whose(u8),
    Microphone,
    /// Whether the last seconds of all sound are kept, and with the voice.
    OnlySound,
    OnlySoundVoice,
    /// All but what is marked: left out.
    KeepOnly,
    /// The clip starts, or ends, at the picture shown.
    StartHere,
    EndHere,
    /// One picture on, or back.
    Step(bool),
    /// The strip closer, or further away; how close it is, on its slider; and
    /// all of the clip on it.
    Zoom(bool),
    Closer,
    All,
    /// Other clips to come after this one: to be picked, those picked added,
    /// or none after all.
    AddClips,
    Added,
    AddNone,
    /// The part that is picked goes before the one before it, or (true) after
    /// the next; or it comes twice.
    Swap(bool),
    Twice,
    /// The clips are made equally loud, or not.
    Even,
    /// What of the picture is seen is set, or no longer: its shape, one of
    /// `frame::SHAPES`; all of the picture in it; the frame closer, and how
    /// long a part takes to get there.
    Crop,
    Shape(u8),
    Whole,
    FrameBy(bool),
    Ease(bool),
    /// The frame on the picture, and its corners, from the left top on round.
    Frame,
    FrameCorner(u8),
    /// Something is written on the picture; what is picked of that is typed,
    /// larger, in another look or colour, and comes faster or slower.
    AddText,
    AddZoom,
    Write,
    TextSize(bool),
    TextLook(u8),
    TextColour(u8),
    TextFade(bool),
    /// One of them on the player's picture, and its corner.
    Title(u8),
    TitleCorner(u8),
    /// A song is chosen, that is `k` in the list, or listened to first, or
    /// none; the one that is picked is louder, begins later in it, comes and
    /// goes slower.
    AddMusic,
    NoMusic,
    Song(u16),
    Listen(u16),
    SongLevel(bool),
    SongSkip(bool),
    SongFade(bool),
    /// Which of its beats cuts keep to.
    SongBeats(u8),
    /// What comes and goes, on its lane: a free place there, one of them, its
    /// start or end, and the one picked taken out.
    Blocks(ClipLane),
    Block(ClipLane, u8),
    BlockEnd(ClipLane, u8, bool),
    BlockGone,
    /// The bar under the strip: the part that is shown, and its start or end.
    Roll,
    RollEnd(bool),
    /// One of `tabs::TABS`.
    Tab(u8),
    /// All that the keys do.
    Keys,
    /// One of `mixer::quick`'s choices of the sound.
    Quick(u8),
    /// A track, on or off; and picked.
    Voice(u8),
    Track(u8),
    /// How loud a track is, on its slider.
    Volume(u8),
    /// A step louder, or quieter; and as loud as it was recorded.
    Louder(u8, bool),
    Level(u8),
    /// A track's lane.
    Lane(u8),
    /// Of the part picked out on a lane: where it starts and ends,
    PartStart,
    PartEnd,
    /// how long it takes to fade in there, or out, by its corner,
    Corner(bool),
    /// not heard, or as loud as the rest again,
    Mute,
    /// louder or quieter, and faded into for longer or shorter,
    PartLevel(bool),
    PartFade(bool),
    /// come in over it, or go out,
    FadeIn,
    FadeOut,
    /// and no other track heard in it.
    Alone,
}

/// Whether the bar needs to be redrawn this frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Change {
    Nothing,
    #[default]
    /// Redraw (first frame, resize, clock/title/workspace change).
    Full,
}

#[derive(Clone, Debug)]
pub struct BarModel {
    /// Live compositor state (workspaces for every output + focused title),
    /// from whichever backend `compositor::detect` picked.
    pub comp: CompState,
    /// MPRIS now playing (drives the droplet left of the clock).
    pub np: NowPlaying,
    /// Volume/brightness levels 0..=1 and whether a backlight exists.
    pub vol: f32,
    pub muted: bool,
    pub bright: f32,
    pub has_backlight: bool,
    /// pulse, which the bar's heart opens, is installed.
    pub has_pulse: bool,
    /// Cached clock ("HH:MM") and date ("TUE · NOV 24"); only reformatted when
    /// the value changes.
    pub clock: String,
    pub date: String,
    /// How long something has been recorded ("0:12"), beside the clock.
    pub recording: Option<String>,
}

impl Default for BarModel {
    fn default() -> Self {
        Self {
            comp: CompState::default(),
            np: NowPlaying::default(),
            vol: 0.0,
            muted: false,
            bright: 0.0,
            has_backlight: false,
            has_pulse: false,
            clock: String::new(),
            date: String::new(),
            recording: None,
        }
    }
}

impl BarModel {
    /// Update volume/mute; returns true only if either changed.
    pub fn set_volume(&mut self, vol: f32, muted: bool) -> bool {
        let changed = (self.vol - vol).abs() > 0.0005 || self.muted != muted;
        self.vol = vol;
        self.muted = muted;
        changed
    }

    /// Update brightness (`None` = no backlight); true only if changed.
    pub fn set_brightness(&mut self, b: Option<f32>) -> bool {
        let (has, v) = (b.is_some(), b.unwrap_or(0.0));
        let changed = self.has_backlight != has || (self.bright - v).abs() > 0.0005;
        self.has_backlight = has;
        self.bright = v;
        changed
    }

    /// Replace now-playing; returns true only if it changed.
    pub fn set_np(&mut self, np: &NowPlaying) -> bool {
        if self.np == *np {
            false
        } else {
            self.np = np.clone();
            true
        }
    }

    /// Replace the compositor state; returns true only if it changed.
    pub fn set_comp(&mut self, s: &CompState) -> bool {
        if self.comp == *s {
            false
        } else {
            self.comp = s.clone();
            true
        }
    }

    /// Update the clock; returns true only if the text changed.
    pub fn set_clock(&mut self, now: &str) -> bool {
        if self.clock == now {
            false
        } else {
            self.clock = now.to_string();
            true
        }
    }

    /// Update the date; returns true only if the text changed.
    pub fn set_date(&mut self, date: &str) -> bool {
        if self.date == date {
            false
        } else {
            self.date = date.to_string();
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_clock_reports_change_only_when_value_differs() {
        let mut m = BarModel::default();
        assert!(m.set_clock("13:52"), "first set must report change");
        assert!(!m.set_clock("13:52"), "same value must report no change");
        assert!(m.set_clock("13:53"), "new value must report change");
    }

    #[test]
    fn set_date_reports_change_only_when_value_differs() {
        let mut m = BarModel::default();
        assert!(m.set_date("TUE · NOV 24"));
        assert!(!m.set_date("TUE · NOV 24"));
    }

    #[test]
    fn set_comp_reports_change_only_when_value_differs() {
        let mut m = BarModel::default();
        let s = CompState { workspaces: Vec::new(), title: "x".into(), ..Default::default() };
        assert!(m.set_comp(&s));
        assert!(!m.set_comp(&s));
    }
}
