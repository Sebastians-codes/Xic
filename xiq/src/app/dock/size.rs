//! How large a dock is, as the user chose it (Settings → Dock), per monitor.
//! Its heights and widths are the bar's, so that the same choice has the two
//! look alike.

use super::{BESIDE, DockLook, ICON};
use crate::bar::full::gaps;
use crate::bar::size::{self, FLOAT_WIDTHS, HEIGHTS};

/// How large its icons are, in percent of its height.
pub const ICONS: [u8; 4] = [60, 73, 78, 83];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub height: u8,
    pub icons: u8,
    /// In percent of its edge; `None`: as long as what is on it.
    pub width: Option<u8>,
}

impl Default for Size {
    fn default() -> Self {
        Self { height: size::Size::default().height, icons: ICONS[1], width: None }
    }
}

impl Size {
    /// What a file says, within what is offered.
    pub fn read(kept: &serde_json::Value) -> Self {
        let of = |key: &str, all: [u8; 4]| kept[key].as_u64().map(|v| v.clamp(all[0] as u64, all[3] as u64) as u8);
        let usual = Self::default();
        Self { height: of("height", HEIGHTS).unwrap_or(usual.height), icons: of("icons", ICONS).unwrap_or(usual.icons), width: of("width", FLOAT_WIDTHS) }
    }

    pub fn kept(self) -> serde_json::Value {
        serde_json::json!({"height": self.height, "icons": self.icons, "width": self.width})
    }

    /// How long one is that is not as long as its edge, `whole`, whose icons
    /// need so much.
    pub(super) fn long(self, look: DockLook, need: u32, whole: u32) -> u32 {
        let most = whole.saturating_sub(2 * gaps().0);
        let chosen = self.width.filter(|_| look.widens()).map_or(0, |w| most * w as u32 / 100);
        need.max(chosen)
    }
}

/// A look's measures (layout px).
pub(super) struct Measures {
    /// Between the screen's edge and the body.
    pub off: u32,
    /// How deep the body is.
    pub thick: u32,
    /// From the screen's edge to the icons, and how large those are.
    pub lift: u32,
    pub icon: u32,
    /// From one icon to the next.
    pub cell: u32,
    /// What the body has beside its first and its last icon.
    pub pad: u32,
    /// How far it flares into the edge, beside the body.
    pub flare: u32,
    pub round: f32,
    /// How deep the middle of the marks of open windows is.
    pub mark: f32,
    /// How far around an icon it is lit and takes the pointer.
    pub beside: u32,
    /// How much further apart its two parts are than its icons, and how long
    /// the line between them.
    pub part: u32,
    pub line: u32,
}

impl Measures {
    /// Those that a look was drawn up with: what the others are in proportion to.
    fn drawn(look: DockLook) -> Self {
        let droplet =
            Measures { off: 0, thick: ICON + 2 * 12, lift: 12, icon: ICON, cell: 56, pad: 12, flare: 12, round: 18.0, mark: 4.0, beside: BESIDE, part: 14, line: 28 };
        match look {
            DockLook::Droplet => droplet,
            DockLook::Floating => Measures { off: 8, lift: 20, flare: 0, mark: 14.0, ..droplet },
            DockLook::Islands => Measures { off: 8, thick: 64, lift: 20, cell: ICON + 22, pad: 7, flare: 0, round: 16.0, mark: 14.0, ..droplet },
            // (The flares of two beside each other meet at the edge.)
            DockLook::Tabs => Measures { thick: 64, cell: ICON + 28, pad: 6, flare: 8, round: 16.0, mark: 5.0, ..droplet },
            DockLook::Shelf => Measures { thick: 24, pad: 16, flare: 10, round: 10.0, mark: 6.0, ..droplet },
            DockLook::Full | DockLook::Curved => Measures { thick: 60, lift: 9, flare: 0, round: 0.0, mark: 3.0, ..droplet },
        }
    }

    pub fn new(look: DockLook, size: Size) -> Self {
        let drawn = Self::drawn(look);
        // The height that goes with.
        const FULL: u32 = 60;
        // (As the bar's, a height is from the screen's edge on, the gap of one
        // that is off it included, which is then the bar's too.)
        let off = if drawn.off > 0 { gaps().0 } else { 0 };
        let high = size.height as u32 - off;
        let of = |v: u32| (v * high + FULL / 2) / FULL;
        let icon = (high * size.icons as u32 + 50) / 100;
        let scaled = |v: f32| v * high as f32 / FULL as f32;
        let (thick, under) = if look == DockLook::Shelf {
            // The icons stand out of it, whatever their size.
            (of(drawn.thick), of(drawn.lift))
        } else {
            // What is left beside the icons, shared out as it was drawn.
            let (below, all) = (drawn.lift - drawn.off, drawn.thick - drawn.icon);
            (high, ((high - icon) * below).div_ceil(all))
        };
        // (Above the icons, which a shelf has nothing of.)
        let over = if look == DockLook::Shelf { BESIDE } else { thick - under - icon };
        Measures {
            off,
            thick,
            lift: off + under,
            icon,
            cell: icon + of(drawn.cell - drawn.icon),
            pad: of(drawn.pad),
            flare: of(drawn.flare),
            round: scaled(drawn.round),
            mark: off as f32 + (drawn.mark - drawn.off as f32).min(under as f32 / 2.0),
            beside: of(BESIDE).min(over),
            part: of(drawn.part),
            line: of(drawn.line),
        }
    }

    /// Of a length that is `v` with icons as they were drawn up.
    pub fn by_icon(&self, v: f32) -> f32 {
        v * self.icon as f32 / ICON as f32
    }
}

#[cfg(test)]
#[path = "size_tests.rs"]
mod tests;
