//! Which connector, mode, CRTC and plane to show on, from what the card
//! says of itself. Pure.

use std::cmp::Reverse;

use layout::Size;

use super::uapi::{self, ModeInfo};
use crate::modes::{self, Mode, Wish};

/// A connector as the card describes it.
#[derive(Debug, Clone, Default)]
pub struct Connector {
    pub id: u32,
    /// `connector_type` and which one of that type.
    pub kind: (u32, u32),
    pub connected: bool,
    pub modes: Vec<ModeInfo>,
    /// The CRTCs its encoders can be fed from, by their index.
    pub crtcs: u32,
    /// The CRTC feeding it now, if any.
    pub crtc: u32,
}

/// A plane as the card describes it.
#[derive(Debug, Clone, Default)]
pub struct Plane {
    pub id: u32,
    pub crtcs: u32,
    pub primary: bool,
    pub cursor: bool,
    pub formats: Vec<u32>,
}

impl Connector {
    /// As the kernel and other tools name it: `eDP-2`.
    pub fn name(&self) -> String {
        let kinds = [
            "Unknown",
            "VGA",
            "DVI-I",
            "DVI-D",
            "DVI-A",
            "Composite",
            "SVIDEO",
            "LVDS",
            "Component",
            "DIN",
            "DP",
            "HDMI-A",
            "HDMI-B",
            "TV",
            "eDP",
            "Virtual",
            "DSI",
            "DPI",
            "Writeback",
            "SPI",
            "USB",
        ];
        let kind = kinds.get(self.kind.0 as usize).unwrap_or(&"Unknown");
        format!("{kind}-{}", self.kind.1)
    }

    /// Whether it is a panel built into the machine: LVDS, eDP or DSI.
    pub fn internal(&self) -> bool {
        matches!(self.kind.0, 7 | 14 | 16)
    }

    fn usable(&self) -> bool {
        self.connected && mode(&self.modes).is_some()
    }
}

/// The connectors to show on, built-in panels first: all with a display, or
/// only the one named.
pub fn shown<'a>(all: &'a [Connector], named: Option<&str>) -> Vec<&'a Connector> {
    let wanted = |c: &&Connector| c.usable() && named.is_none_or(|name| c.name() == name);
    let mut found: Vec<&Connector> = all.iter().filter(wanted).collect();
    found.sort_by_key(|c| !c.internal());
    found
}

/// The mode a connector is set to: a built-in panel's size at its highest
/// rate, any other display's own preference.
pub fn mode_for(connector: &Connector) -> Option<ModeInfo> {
    match connector.internal() {
        true => mode(&connector.modes),
        false => preferred(&connector.modes).or_else(|| mode(&connector.modes)),
    }
}

/// What a display is set to, of what it offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub mode: ModeInfo,
    /// What it is set to while the user chose nothing.
    pub usual: ModeInfo,
    /// Each size and rate once, the largest first and of those the fastest.
    pub all: Vec<Mode>,
}

/// The size and the rate of a mode, all that the user knows of it.
fn seen(mode: &ModeInfo) -> (Size, u32) {
    let size = Size {
        w: mode.hdisplay.into(),
        h: mode.vdisplay.into(),
    };
    (size, u32::try_from(millihertz(mode)).unwrap_or(0))
}

/// What to set a connector to: what the user wishes for if the display offers
/// it and it is none of `refused`, else its usual mode. `None` if it has none.
pub fn offer(connector: &Connector, wish: Option<&Wish>, refused: &[ModeInfo]) -> Option<Offer> {
    let usual = mode_for(connector)?;
    let good = |m: &&ModeInfo| m.flags & uapi::MODE_FLAG_INTERLACE == 0 && seen(m).1 > 0;
    let modes = || connector.modes.iter().filter(good);
    let wished = wish.and_then(|w| w.among(modes().map(seen)));
    let wished = wished.and_then(|at| modes().nth(at).copied());
    // One that differs in nothing the user knows of is no other mode.
    let other = wished.filter(|m| seen(m) != seen(&usual) && !refused.contains(m));
    let mode = other.unwrap_or(usual);
    let mut all: Vec<Mode> = Vec::new();
    for (size, refresh) in modes().map(seen) {
        if all.iter().all(|m| (m.size, m.refresh) != (size, refresh)) {
            all.push(Mode {
                size,
                refresh,
                current: seen(&mode) == (size, refresh),
                usual: seen(&usual) == (size, refresh),
            });
        }
    }
    let area = |s: Size| i64::from(s.w) * i64::from(s.h);
    all.sort_by_key(|m| Reverse((area(m.size), m.size.w, m.refresh)));
    all.truncate(modes::MOST);
    Some(Offer { mode, usual, all })
}

/// The mode the display prefers, unless it is an interlaced one.
fn preferred(modes: &[ModeInfo]) -> Option<ModeInfo> {
    let preferred = |m: &&ModeInfo| {
        m.kind & uapi::MODE_TYPE_PREFERRED != 0 && m.flags & uapi::MODE_FLAG_INTERLACE == 0
    };
    modes.iter().find(preferred).copied()
}

/// How one connector is fed: its CRTC, by index among the card's, and the
/// primary plane over that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feed {
    pub connector: u32,
    pub crtc: usize,
    pub plane: u32,
}

/// Gives each of `shown` a CRTC and primary plane of its own, taking
/// `format`. Those in `kept` stay as they are; one for which nothing is left
/// is left out.
pub fn assign(
    shown: &[&Connector],
    crtcs: &[u32],
    planes: &[Plane],
    kept: &[Feed],
    format: u32,
) -> Vec<Feed> {
    let stays = |f: &&Feed| shown.iter().any(|c| c.id == f.connector);
    let mut fed: Vec<Feed> = kept.iter().filter(stays).copied().collect();
    for connector in shown {
        if fed.iter().any(|f| f.connector == connector.id) {
            continue;
        }
        let free = |index: usize| {
            let taken = fed.iter().any(|f| f.crtc == index);
            let can = index < 32 && connector.crtcs & 1 << index != 0 && !taken;
            let spare = |p: &&Plane| fed.iter().all(|f| f.plane != p.id);
            let found = planes.iter().filter(spare).find(|p| fits(p, index, format));
            can.then(|| found.map(|p| (index, p.id))).flatten()
        };
        // The one feeding it now saves a switch.
        let now = crtcs.iter().position(|&c| c == connector.crtc);
        let found = now
            .and_then(free)
            .or_else(|| (0..crtcs.len()).find_map(free));
        if let Some((crtc, plane)) = found {
            fed.push(Feed {
                connector: connector.id,
                crtc,
                plane,
            });
        }
    }
    fed
}

/// A cursor plane for the CRTC with that index that takes `format` and is not
/// among `taken`.
pub fn cursor_plane(planes: &[Plane], crtc: usize, format: u32, taken: &[u32]) -> Option<u32> {
    let fits = |p: &&Plane| {
        let over = crtc < 32 && p.crtcs & 1 << crtc != 0;
        p.cursor && over && p.formats.contains(&format) && !taken.contains(&p.id)
    };
    planes.iter().find(fits).map(|p| p.id)
}

/// A plane for that CRTC that lies over the primary one, the cursor's aside,
/// takes `format` and is not among `taken`.
pub fn overlay_plane(planes: &[Plane], crtc: usize, format: u32, taken: &[u32]) -> Option<u32> {
    let fits = |p: &&Plane| {
        let over = crtc < 32 && p.crtcs & 1 << crtc != 0;
        let free = !p.primary && !p.cursor && !taken.contains(&p.id);
        free && over && p.formats.contains(&format)
    };
    planes.iter().find(fits).map(|p| p.id)
}

/// How many thousandths of a refresh a second this mode makes.
pub fn millihertz(mode: &ModeInfo) -> u64 {
    let mut lines = u64::from(mode.vtotal) * u64::from(mode.htotal);
    if mode.flags & uapi::MODE_FLAG_DBLSCAN != 0 {
        lines *= 2;
    }
    let mut ticks = u64::from(mode.clock) * 1_000_000;
    if mode.flags & uapi::MODE_FLAG_INTERLACE != 0 {
        ticks *= 2;
    }
    (ticks + lines / 2).checked_div(lines).unwrap_or(0)
}

/// Nanoseconds from one refresh to the next.
pub fn refresh_ns(mode: &ModeInfo) -> u32 {
    let ns = 1_000_000_000_000_u64.checked_div(millihertz(mode));
    ns.and_then(|ns| u32::try_from(ns).ok()).unwrap_or(0)
}

/// The mode to set: the size of the display's preferred one, or else the
/// largest, at the highest rate offered for it. Never an interlaced one.
pub fn mode(modes: &[ModeInfo]) -> Option<ModeInfo> {
    let whole = || {
        let progressive = |m: &&ModeInfo| m.flags & uapi::MODE_FLAG_INTERLACE == 0;
        modes.iter().filter(progressive)
    };
    let size = |m: &ModeInfo| (m.hdisplay, m.vdisplay);
    let preferred = whole().find(|m| m.kind & uapi::MODE_TYPE_PREFERRED != 0);
    let largest = || whole().max_by_key(|m| u32::from(m.hdisplay) * u32::from(m.vdisplay));
    let wanted = size(preferred.or_else(largest)?);
    // Of equals the first, as the card lists them best first.
    let same = whole().filter(|m| size(m) == wanted);
    same.rev().max_by_key(|m| millihertz(m)).copied()
}

/// Whether this is a primary plane of the CRTC with that index that takes
/// `format`.
fn fits(plane: &Plane, crtc: usize, format: u32) -> bool {
    plane.primary && crtc < 32 && plane.crtcs & 1 << crtc != 0 && plane.formats.contains(&format)
}

/// The layouts (format modifiers) a plane's `IN_FORMATS` blob lists for
/// `format`; none for a blob that makes no sense.
pub fn modifiers(blob: &[u8], format: u32) -> Vec<u64> {
    parse_formats(blob, format).unwrap_or_default()
}

fn parse_formats(blob: &[u8], format: u32) -> Option<Vec<u64>> {
    let word = |at: usize| {
        let bytes = blob.get(at..at.checked_add(4)?)?;
        Some(u32::from_ne_bytes(bytes.try_into().ok()?))
    };
    let long = |at: usize| Some(u64::from(word(at)?) | u64::from(word(at.checked_add(4)?)?) << 32);
    let (formats, at) = (word(8)? as usize, word(12)? as usize);
    let (count, first) = (word(16)? as usize, word(20)? as usize);
    let index = (0..formats).find(|i| word(at + i * 4) == Some(format))?;
    let mut found = Vec::new();
    for entry in 0..count {
        // Which 64 formats from `offset` on this modifier goes with.
        let start = first.checked_add(entry.checked_mul(24)?)?;
        let (mask, offset) = (long(start)?, word(start + 8)? as usize);
        let bit = index.checked_sub(offset).filter(|&b| b < 64);
        if bit.is_some_and(|bit| mask & 1 << bit != 0) {
            found.push(long(start + 16)?);
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests;
