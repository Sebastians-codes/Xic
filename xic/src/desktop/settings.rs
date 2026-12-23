//! The settings that can be changed while xic runs (`xic set`): their names,
//! the values they take and what a value does. xic persists nothing:
//! `config.rs` stays what it starts with, and xiq sends again what was
//! changed on its settings page.

use std::fmt::Write;
use std::time::Duration;

use layout::{Action, Config, Tune, ViewMode};

use super::Desktop;
use crate::config;
use crate::render::scale;
use crate::render::scene::Look;
use crate::server::{SettingInfo, Snapshot};

mod shadow;

/// The widest gap between windows, and ring around one, in pixels.
const MOST_GAPS: i32 = 256;
const MOST_RING: i32 = 64;
const MOST_RADIUS: i32 = 128;
const MOST_PRESETS: usize = 16;
const MOST_PASSES: i32 = 6;
const MOST_OFFSET: i32 = 32;
const MOST_COOLDOWN_MS: u64 = 10_000;
const MOST_FADE_MS: u64 = 2000;
/// Softer than this and a scroll takes seconds to arrive.
const STIFFNESS: std::ops::RangeInclusive<f64> = 100.0..=100_000.0;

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
    Shadow(bool),
    ShadowRadius(i32),
    ShadowOffset(i32),
    ShadowColour(u32),
    /// Under the focused window, and under the others.
    ShadowStrength(f32),
    ShadowInactive(f32),
    FocusRingWidth(i32),
    ClientRingWidth(i32),
    CornerRadius(i32),
    LayerCornerRadius(i32),
    ActiveOpacity(f32),
    InactiveOpacity(f32),
    Overlay(bool),
    Blur(bool),
    BlurPasses(i32),
    BlurOffset(i32),
    /// Of every monitor with none of its own, in 120ths.
    Scale(u32),
    /// Of the monitor on this connector alone.
    ScaleOf(String, u32),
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
}

/// What a value of a setting looks like, for the list and for errors.
struct Key {
    name: &'static str,
    takes: &'static str,
    /// How a settings page may step through it (`xic_shell_v1.setting`).
    shape: &'static str,
    read: fn(&str) -> Option<Change>,
    show: fn(&Now<'_>) -> String,
}

/// The settings as they are.
struct Now<'a> {
    layout: &'a Config,
    look: &'a Look,
    overlay: bool,
    scale: u32,
    follows: bool,
    animations: bool,
    direct: bool,
    fade: Duration,
    swipe: (f64, Duration),
    focus_fade: Duration,
}

const FRACTION: &str = "a share of the work area, above 0 and at most 1";
const COLOUR: &str = "a colour as RRGGBB";
const RING: &str = "pixels, 0 to 64";
const RADIUS: &str = "pixels, 0 to 128";
const OPACITY: &str = "above 0 and at most 1";

/// Every setting there is.
fn keys() -> impl Iterator<Item = &'static Key> {
    KEYS.iter().chain(shadow::KEYS.iter())
}

const KEYS: [Key; 27] = [
    Key {
        name: "focus-follows-mouse",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::FocusFollowsMouse),
        show: |now| on_off(now.follows),
    },
    Key {
        name: "scale",
        shape: "number 1 3 0.25",
        takes: "1 to 3, after a connector for that monitor alone",
        read: read_scale,
        show: |now| (f64::from(now.scale) / f64::from(scale::ONE)).to_string(),
    },
    Key {
        name: "gaps",
        shape: "number 0 256 2",
        takes: "pixels, 0 to 256",
        read: |v| whole(v, MOST_GAPS).map(|g| Change::Layout(Tune::Gaps(g))),
        show: |now| now.layout.gaps.to_string(),
    },
    Key {
        name: "default-width",
        shape: "number 0.1 1 0.05",
        takes: FRACTION,
        read: |v| fraction(v).map(|f| Change::Layout(Tune::DefaultWidth(f))),
        show: |now| now.layout.default_width.to_string(),
    },
    Key {
        name: "presets",
        shape: "text",
        takes: "up to 16 rising shares, as 0.33,0.5,1",
        read: |v| presets(v).map(|p| Change::Layout(Tune::Presets(p))),
        show: |now| {
            let each: Vec<_> = now.layout.presets.iter().map(f64::to_string).collect();
            each.join(",")
        },
    },
    Key {
        name: "width-step",
        shape: "number 0.05 0.5 0.05",
        takes: FRACTION,
        read: |v| fraction(v).map(|f| Change::Layout(Tune::WidthStep(f))),
        show: |now| now.layout.width_step.to_string(),
    },
    Key {
        name: "min-width",
        shape: "number 0.05 0.5 0.05",
        takes: FRACTION,
        read: |v| fraction(v).map(|f| Change::Layout(Tune::MinWidth(f))),
        show: |now| now.layout.min_width.to_string(),
    },
    Key {
        name: "wheel-cooldown-ms",
        shape: "number 0 1000 50",
        takes: "milliseconds, 0 to 10000",
        read: |v| {
            let ms = v.parse().ok().filter(|&ms| ms <= MOST_COOLDOWN_MS)?;
            let cooldown = Duration::from_millis(ms);
            Some(Change::Layout(Tune::WheelCooldown(cooldown)))
        },
        show: |now| now.layout.wheel_cooldown.as_millis().to_string(),
    },
    Key {
        name: "view-mode",
        shape: "choice snap center",
        takes: "snap or center",
        read: |v| {
            let mode = match v {
                "snap" => ViewMode::SnapToEdge,
                "center" => ViewMode::Center,
                _ => return None,
            };
            Some(Change::Layout(Tune::ViewMode(mode)))
        },
        show: |now| match now.layout.view_mode {
            ViewMode::SnapToEdge => "snap".into(),
            ViewMode::Center => "center".into(),
        },
    },
    Key {
        name: "spring-stiffness",
        shape: "number 100 10000 100",
        takes: "a number, 100 to 100000",
        read: |v| {
            let k = v.parse().ok().filter(|k| STIFFNESS.contains(k))?;
            Some(Change::Layout(Tune::SpringStiffness(k)))
        },
        show: |now| now.layout.spring_stiffness.to_string(),
    },
    Key {
        name: "background",
        shape: "colour",
        takes: COLOUR,
        read: |v| colour(v).map(Change::Background),
        show: |now| format!("{:06x}", now.look.background),
    },
    Key {
        name: "focus-ring",
        shape: "colour",
        takes: COLOUR,
        read: |v| colour(v).map(Change::FocusRing),
        show: |now| format!("{:06x}", now.look.focus_ring),
    },
    Key {
        name: "focus-ring-width",
        shape: "number 0 16 1",
        takes: RING,
        read: |v| whole(v, MOST_RING).map(Change::FocusRingWidth),
        show: |now| now.look.focus_ring_width.to_string(),
    },
    Key {
        name: "client-ring-width",
        shape: "number 0 16 1",
        takes: RING,
        read: |v| whole(v, MOST_RING).map(Change::ClientRingWidth),
        show: |now| now.look.client_ring_width.to_string(),
    },
    Key {
        name: "blur",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::Blur),
        show: |now| on_off(now.look.blur.on),
    },
    Key {
        name: "blur-passes",
        shape: "number 1 6 1",
        takes: "1 to 6",
        read: |v| {
            let passes = whole(v, MOST_PASSES).filter(|&p| p > 0)?;
            Some(Change::BlurPasses(passes))
        },
        show: |now| now.look.blur.passes.to_string(),
    },
    Key {
        name: "blur-offset",
        shape: "number 0 32 1",
        takes: "pixels, 0 to 32",
        read: |v| whole(v, MOST_OFFSET).map(Change::BlurOffset),
        show: |now| now.look.blur.offset.to_string(),
    },
    Key {
        name: "corner-radius",
        shape: "number 0 128 2",
        takes: RADIUS,
        read: |v| whole(v, MOST_RADIUS).map(Change::CornerRadius),
        show: |now| now.look.corner_radius.to_string(),
    },
    Key {
        name: "layer-corner-radius",
        shape: "number 0 128 2",
        takes: RADIUS,
        read: |v| whole(v, MOST_RADIUS).map(Change::LayerCornerRadius),
        show: |now| now.look.layer_corner_radius.to_string(),
    },
    Key {
        name: "active-opacity",
        shape: "number 0.1 1 0.05",
        takes: OPACITY,
        read: |v| opacity(v).map(Change::ActiveOpacity),
        show: |now| now.look.active_opacity.to_string(),
    },
    Key {
        name: "inactive-opacity",
        shape: "number 0.1 1 0.05",
        takes: OPACITY,
        read: |v| opacity(v).map(Change::InactiveOpacity),
        show: |now| now.look.inactive_opacity.to_string(),
    },
    Key {
        name: "overlay",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::Overlay),
        show: |now| on_off(now.overlay),
    },
    Key {
        name: "direct-scanout",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::DirectScanout),
        show: |now| on_off(now.direct),
    },
    Key {
        name: "animations",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::Animations),
        show: |now| on_off(now.animations),
    },
    Key {
        name: "animation-ms",
        shape: "number 0 2000 50",
        takes: "milliseconds a window takes to open or close, 0 to 2000",
        read: |v| {
            let ms = v.parse().ok().filter(|&ms| ms <= MOST_FADE_MS)?;
            Some(Change::FadeMs(ms))
        },
        show: |now| now.fade.as_millis().to_string(),
    },
    Key {
        name: "swipe-speed",
        shape: "number 5 100 5",
        takes: "pixels for a millimetre of finger, 1 to 200",
        read: |v| {
            let speed = v.parse().ok().filter(|s| (1.0..=200.0).contains(s));
            speed.map(Change::SwipeSpeed)
        },
        show: |now| now.swipe.0.to_string(),
    },
    Key {
        name: "swipe-throw",
        shape: "number 0 1000 50",
        takes: "milliseconds a flick carries on, 0 to 1000",
        read: |v| {
            let ms = v.parse().ok().filter(|&ms| ms <= 1000);
            ms.map(Change::SwipeThrow)
        },
        show: |now| now.swipe.1.as_millis().to_string(),
    },
];

fn switch(value: &str) -> Option<bool> {
    match value {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.into()
}

fn whole(value: &str, most: i32) -> Option<i32> {
    value.parse().ok().filter(|n| (0..=most).contains(n))
}

fn fraction(value: &str) -> Option<f64> {
    value.parse().ok().filter(|&f| f > 0.0 && f <= 1.0)
}

fn opacity(value: &str) -> Option<f32> {
    value.parse().ok().filter(|&o| o > 0.0 && o <= 1.0)
}

/// A scale for every monitor, or a connector and the scale of its monitor.
fn read_scale(value: &str) -> Option<Change> {
    match value.split_once(' ') {
        Some((connector, own)) => {
            let own = monitor_scale(own.trim())?;
            Some(Change::ScaleOf(connector.to_owned(), own))
        }
        None => monitor_scale(value).map(Change::Scale),
    }
}

/// A scale to the nearest 120th.
fn monitor_scale(value: &str) -> Option<u32> {
    let asked: f64 = value.parse().ok()?;
    let steps = (asked * f64::from(scale::ONE)).round();
    let fits = (f64::from(scale::ONE)..=f64::from(scale::MOST)).contains(&steps);
    fits.then_some(steps as u32)
}

fn presets(value: &str) -> Option<Vec<f64>> {
    let shares = value.split(',').map(|one| fraction(one.trim()));
    let shares: Vec<f64> = shares.collect::<Option<_>>()?;
    let rising = shares.windows(2).all(|pair| pair[0] < pair[1]);
    (shares.len() <= MOST_PRESETS && rising).then_some(shares)
}

fn colour(value: &str) -> Option<u32> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    let hex = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    u32::from_str_radix(digits, 16).ok().filter(|_| hex)
}

/// What setting `key` to `value` means, or why it means nothing.
pub fn read(key: &str, value: &str) -> Result<Change, String> {
    let found = keys().find(|k| k.name == key);
    let found = found.ok_or_else(|| format!("unknown setting {key:?}; `xic set` lists them"))?;
    (found.read)(value).ok_or_else(|| format!("{key} takes {}, not {value:?}", found.takes))
}

impl Desktop {
    /// What setting `key` to `value` means to this desktop, or why it means
    /// nothing to it.
    pub fn read_setting(&self, key: &str, value: &str) -> Result<Change, String> {
        match read(key, value)? {
            Change::ScaleOf(connector, _) if self.on_connector(&connector).is_none() => {
                Err(format!("there is no monitor on {connector:?}"))
            }
            change => Ok(change),
        }
    }

    /// Every setting, as it is and as it may be: a line each.
    pub fn settings(&self) -> String {
        let now = self.settings_now();
        let mut text = String::new();
        for key in keys() {
            let value = (key.show)(&now);
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{} {value}    ({})", key.name, key.takes);
        }
        text
    }

    /// Whether surfaces that ask for blur behind them get it.
    pub fn blurs(&self) -> bool {
        self.look.blur.on
    }

    /// What each setting is in a normal run of xic, in the list's order: to
    /// be asked of a desktop nothing has changed yet. A run starts from this
    /// one with [`config::LOOK`] put on.
    pub(super) fn default_settings(&self) -> Vec<String> {
        let now = self.settings_now();
        keys()
            .map(|key| {
                let looks = config::LOOK.iter().find(|l| l.0 == key.name);
                looks.map_or_else(|| (key.show)(&now), |l| l.1.to_owned())
            })
            .collect()
    }

    fn settings_now(&self) -> Now<'_> {
        Now {
            layout: self.layout.config(),
            look: &self.look,
            overlay: self.overlay_shown(),
            scale: self.scale_for_every(),
            follows: self.follows_mouse,
            animations: self.animations(),
            direct: self.direct.on,
            fade: self.fades.duration,
            swipe: (self.swipes.speed, self.swipes.throw),
            focus_fade: self.fades.focus,
        }
    }

    /// Writes every setting into `into` for the shell, if any changed since
    /// it was last written there.
    pub(super) fn write_settings(&self, into: &mut Snapshot) {
        if into.settings_version == self.settings_version && !into.settings.is_empty() {
            return;
        }
        let now = self.settings_now();
        into.settings.clear();
        let each = keys().zip(&self.defaults);
        into.settings.extend(each.map(|(key, default)| SettingInfo {
            name: key.name,
            value: (key.show)(&now),
            default: default.clone(),
            takes: key.takes,
            shape: key.shape,
        }));
        into.settings_version = self.settings_version;
    }

    /// A setting changed: the shell is to hear.
    pub(super) fn settings_touched(&mut self) {
        self.settings_version += 1;
        self.changed = true;
    }

    /// Changes a setting until xic ends.
    pub fn change(&mut self, change: Change) {
        self.settings_touched();
        match change {
            Change::Layout(tune) => return self.apply(Action::Tune(tune)),
            Change::Background(colour) => self.look.background = colour,
            Change::FocusRing(colour) => {
                (self.look.focus_ring, self.look.focus_ring_end) = (colour, colour);
            }
            Change::FocusRingEnd(colour) => self.look.focus_ring_end = colour,
            Change::FocusRingAngle(angle) => self.look.ring_angle = angle,
            Change::FocusRingOpacity(opacity) => self.look.ring_opacity = opacity,
            Change::FocusFadeMs(ms) => self.fades.focus = Duration::from_millis(ms),
            Change::Shadow(on) => self.look.shadow.on = on,
            Change::ShadowRadius(radius) => self.look.shadow.radius = radius,
            Change::ShadowOffset(offset) => self.look.shadow.offset = offset,
            Change::ShadowColour(colour) => self.look.shadow.colour = colour,
            Change::ShadowStrength(strength) => self.look.shadow.strength = strength,
            Change::ShadowInactive(strength) => self.look.shadow.inactive = strength,
            Change::FocusRingWidth(width) => self.look.focus_ring_width = width,
            Change::ClientRingWidth(width) => self.look.client_ring_width = width,
            Change::Blur(on) => self.look.blur.on = on,
            Change::BlurPasses(passes) => self.look.blur.passes = passes,
            Change::BlurOffset(offset) => self.look.blur.offset = offset,
            Change::CornerRadius(radius) => self.look.corner_radius = radius,
            Change::LayerCornerRadius(radius) => self.look.layer_corner_radius = radius,
            Change::ActiveOpacity(opacity) => self.look.active_opacity = opacity,
            Change::InactiveOpacity(opacity) => self.look.inactive_opacity = opacity,
            Change::Overlay(shown) => return self.show_overlay(shown),
            Change::Scale(scale) => return self.set_scale(scale),
            Change::ScaleOf(connector, scale) => {
                if let Some(number) = self.on_connector(&connector) {
                    self.set_scale_of(number, scale);
                }
                return;
            }
            Change::FocusFollowsMouse(follows) => self.follows_mouse = follows,
            Change::Animations(on) => return self.set_animations(on),
            Change::FadeMs(ms) => self.fades.duration = Duration::from_millis(ms),
            Change::DirectScanout(on) => self.direct.on = on,
            Change::SwipeSpeed(speed) => self.swipes.speed = speed,
            Change::SwipeThrow(ms) => self.swipes.throw = Duration::from_millis(ms),
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests;
