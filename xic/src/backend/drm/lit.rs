//! What is lit on a card, and what of it a mode set has to darken. Pure.

use super::atomic::{Other, Pipe};

/// A connector, its `CRTC_ID` property and the CRTC feeding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connector {
    pub id: u32,
    pub property: u32,
    pub crtc: u64,
}

/// A CRTC, its `ACTIVE` and `MODE_ID` properties and what they hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crtc {
    pub id: u32,
    pub active: (u32, u64),
    pub mode: (u32, u64),
}

/// A plane, its `FB_ID` and `CRTC_ID` properties and what they hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plane {
    pub id: u32,
    pub framebuffer: (u32, u64),
    pub crtc: (u32, u64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lit {
    pub connectors: Vec<Connector>,
    pub crtcs: Vec<Crtc>,
    pub planes: Vec<Plane>,
}

/// Whatever is lit besides what `keep` use: everything not of those pipes, and
/// their overlay planes, which are told anew what they show. A
/// CRTC with a mode but switched off counts, as the kernel wants a connector
/// on every CRTC with a mode.
pub fn others(lit: &Lit, keep: &[Pipe]) -> Vec<Other> {
    let planes = lit.planes.iter().filter(|plane| {
        plane.framebuffer.1 != 0
            && keep
                .iter()
                .all(|p| p.plane != plane.id && p.pointer.map(|o| o.plane) != Some(plane.id))
    });
    let planes = planes.map(|p| Other::Plane(p.id, p.framebuffer.0, p.crtc.0));
    let crtcs = lit.crtcs.iter().filter(|crtc| {
        (crtc.active.1 != 0 || crtc.mode.1 != 0) && keep.iter().all(|p| p.crtc != crtc.id)
    });
    let crtcs = crtcs.map(|c| Other::Crtc(c.id, c.active.0, c.mode.0));
    let connectors = lit
        .connectors
        .iter()
        .filter(|c| c.crtc != 0 && keep.iter().all(|p| p.connector != c.id));
    let connectors = connectors.map(|c| Other::Connector(c.id, c.property));
    planes.chain(crtcs).chain(connectors).collect()
}

/// The ways of the displays already set, but for monitor `number`'s, of all
/// displays by number, whether their mode is still to be set, and way. A mode
/// set leaves only these as they are: what another display of ours was left
/// with before we set it may clash with the way we give this one.
pub fn standing(displays: impl Iterator<Item = (u32, bool, Pipe)>, number: u32) -> Vec<Pipe> {
    let set = displays.filter(|&(n, due, _)| n != number && !due);
    set.map(|d| d.2).collect()
}

#[cfg(test)]
mod tests;
