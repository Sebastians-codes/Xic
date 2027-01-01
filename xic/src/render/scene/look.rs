//! The colours and sizes windows are drawn with.

use super::xray::Xray;
use crate::config;
use crate::render::blur::Blur;

/// The colours and sizes that can be changed while xic runs (`xic set`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub background: u32,
    pub focus_ring: u32,
    /// The ring's gradient runs to this one along `ring_angle` degrees.
    pub focus_ring_end: u32,
    /// What it passes half way, where that is not what lies between the two.
    pub focus_ring_middle: Option<u32>,
    pub ring_angle: i32,
    pub ring_opacity: f32,
    /// A client's ring is of this one colour, RRGGBBAA, not of those above:
    /// they mark other things too, which are to be seen however faint it is.
    pub client_ring: Option<u32>,
    /// Of a demo window's ring, and of a client's; 0 for none.
    pub focus_ring_width: i32,
    pub client_ring_width: i32,
    /// Behind the surfaces that ask for it, and windows made faint.
    pub blur: Blur,
    /// Which surfaces are seen through to the wallpaper alone.
    pub xray: Xray,
    /// Of windows' corners, and of layer surfaces'.
    pub corner_radius: i32,
    pub layer_corner_radius: i32,
    /// Of the focused window, and of every other.
    pub active_opacity: f32,
    pub inactive_opacity: f32,
    pub shadow: ShadowLook,
    /// Of the bars over windows.
    pub titlebar: u32,
}

/// The soft shadow around windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowLook {
    pub on: bool,
    /// How far its edge is spread, and how far it hangs below.
    pub radius: i32,
    pub offset: i32,
    pub colour: u32,
    /// Under the focused window, and under the others.
    pub strength: f32,
    pub inactive: f32,
}

impl ShadowLook {
    /// How strong it is under a window the focus has come to as far as `lit`.
    pub(super) fn at(&self, lit: f32) -> f32 {
        self.inactive + (self.strength - self.inactive) * lit
    }

    /// The same under a floating window.
    pub(super) fn floating_at(&self, lit: f32) -> f32 {
        (self.at(lit) * config::SHADOW_FLOAT).min(1.0)
    }
}

impl Default for ShadowLook {
    fn default() -> Self {
        ShadowLook {
            on: config::SHADOW,
            radius: config::SHADOW_RADIUS,
            offset: config::SHADOW_OFFSET,
            colour: config::SHADOW_COLOUR,
            strength: config::SHADOW_STRENGTH,
            inactive: config::SHADOW_INACTIVE,
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Look {
            background: config::BACKGROUND,
            focus_ring: config::FOCUS_RING,
            focus_ring_end: config::FOCUS_RING_END,
            focus_ring_middle: None,
            ring_angle: config::RING_ANGLE,
            ring_opacity: config::RING_OPACITY,
            client_ring: None,
            focus_ring_width: config::FOCUS_RING_WIDTH,
            client_ring_width: config::CLIENT_RING_WIDTH,
            blur: Blur::default(),
            xray: Xray {
                windows: config::XRAY.0,
                panels: config::XRAY.1,
            },
            corner_radius: config::CORNER_RADIUS,
            layer_corner_radius: config::LAYER_CORNER_RADIUS,
            active_opacity: config::ACTIVE_OPACITY,
            inactive_opacity: config::INACTIVE_OPACITY,
            shadow: ShadowLook::default(),
            titlebar: config::TITLEBAR_COLOUR,
        }
    }
}
