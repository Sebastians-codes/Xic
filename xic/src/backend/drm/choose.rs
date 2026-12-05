//! Which connector, mode, CRTC and plane to show on, from what the card
//! says of itself. Pure.

use super::uapi::{self, ModeInfo};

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
    fn internal(&self) -> bool {
        matches!(self.kind.0, 7 | 14 | 16)
    }

    fn usable(&self) -> bool {
        self.connected && mode(&self.modes).is_some()
    }
}

/// The connector to show on: the one named, else the built-in panel, else
/// the first with a display.
pub fn connector<'a>(all: &'a [Connector], named: Option<&str>) -> Option<&'a Connector> {
    let mut usable = all.iter().filter(|c| c.usable());
    match named {
        Some(name) => usable.find(|c| c.name() == name),
        None => {
            let panel = all.iter().find(|c| c.usable() && c.internal());
            panel.or_else(|| usable.next())
        }
    }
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

/// The CRTC to feed the connector from, as its index among `crtcs`: the one
/// that does so now, else the first that can.
pub fn crtc(connector: &Connector, crtcs: &[u32]) -> Option<usize> {
    let can = |index: usize| index < 32 && connector.crtcs & 1 << index != 0;
    let now = crtcs.iter().position(|&c| c == connector.crtc);
    now.filter(|&i| can(i))
        .or_else(|| (0..crtcs.len()).find(|&i| can(i)))
}

/// The primary plane of the CRTC with that index that takes `format`.
pub fn plane(planes: &[Plane], crtc: usize, format: u32) -> Option<&Plane> {
    planes
        .iter()
        .find(|p| p.primary && crtc < 32 && p.crtcs & 1 << crtc != 0 && p.formats.contains(&format))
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
