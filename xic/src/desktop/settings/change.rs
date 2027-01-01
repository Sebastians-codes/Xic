//! What the settings change, each with a value it can take.

use layout::Tune;

use crate::desktop::fades::Ring;
use crate::desktop::monitors::screens::{Accents, Homes, Put};
use crate::desktop::opens::Own;
use crate::input::binds::Binds;
use crate::input::layouts::{Caps, Layouts};
use crate::input::shortcut::Shortcut;
use crate::modes::Wish;
use crate::{game as game_mode, night as light};

/// A setting with a value it can take.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Layout(Tune),
    Background(u32),
    /// The ring's colour, both ends of its gradient.
    FocusRing(u32),
    /// Then the end it runs to, if not the same.
    FocusRingEnd(u32),
    FocusRingAngle(i32),
    FocusRingOpacity(f32),
    FocusFadeMs(u64),
    /// Milliseconds the ring's and the shadows' colours take to turn.
    ColourFadeMs(u64),
    Shadow(bool),
    ShadowRadius(i32),
    ShadowOffset(i32),
    ShadowColour(u32),
    /// Under the focused window, and under the others.
    ShadowStrength(f32),
    ShadowInactive(f32),
    FocusRingWidth(i32),
    ClientRingWidth(i32),
    /// RRGGBBAA for clients' rings alone; none is the focus ring's colours.
    ClientRing(Option<u32>),
    /// The focus ring's colours on the monitors that have their own.
    Rings(Vec<Ring>),
    /// The accents of each monitor, for programs to take.
    Accents(Vec<Accents>),
    CornerRadius(i32),
    LayerCornerRadius(i32),
    ActiveOpacity(f32),
    InactiveOpacity(f32),
    Overlay(bool),
    Blur(bool),
    BlurPasses(i32),
    BlurOffset(i32),
    BlurCeiling(i32),
    /// Windows are seen through to the wallpaper alone, and panels.
    Xray(bool),
    XrayPanels(bool),
    /// Of every monitor with none of its own, in 120ths.
    Scale(u32),
    /// Of the monitor on this connector alone.
    ScaleOf(String, u32),
    /// Where the monitors lie; none is as the config has them.
    Screens(Vec<Put>),
    /// The sizes and rates they have; none is each one's usual.
    Modes(Vec<Wish>),
    /// The one with the workspaces whose own is missing.
    Primary(Option<String>),
    /// Which workspaces belong to which monitor.
    Workspaces(Vec<Homes>),
    /// Or to none, until something is on them.
    FreeWorkspaces(bool),
    FocusFollowsMouse(bool),
    Animations(bool),
    /// Fullscreen clients' buffers go to the display as they are.
    DirectScanout(bool),
    /// Milliseconds a window takes to grow in or shrink out.
    FadeMs(u64),
    /// Pixels for a millimetre three fingers swipe.
    SwipeSpeed(f64),
    /// Milliseconds a flick carries on.
    SwipeThrow(u64),
    Night(light::Tune),
    Game(game_mode::Tune),
    Clips(crate::desktop::clips::Tune),
    Copies(crate::copying::Tune),
    /// The keys that are the shell's.
    ShellKeys(Vec<Shortcut>),
    /// What keys do instead of what they do as xic comes.
    Binds(Binds),
    /// Windows open floating, not in the strip.
    NewWindowsFloat(bool),
    /// Or on single workspaces, whatever they do elsewhere.
    WorkspacesFloat(Own),
    /// Mod pressed and let go of alone opens the launcher.
    TapLaunches(bool),
    /// Windows have titlebars, on a ground of this colour.
    Titlebars(bool),
    TitlebarColour(u32),
    KeyboardLayouts(Layouts),
    CapsLock(Caps),
    /// Windows are opened again after a restart.
    Reopen(bool),
}
