//! What on a card to show on: each connector, who its display says it is, its
//! mode, the CRTC and plane to feed it and the properties to set. Only asks; any holder of the card's
//! descriptor may, whoever is its master.

use std::io;
use std::path::{Path, PathBuf};

use super::XRGB8888;
use layout::{MonitorId, MonitorName};

use super::atomic::{Other, Overlay, Pipe, PlaneProps};
use super::card::{Card, Property};
use super::choose::{self, Connector, Feed};
use super::dumb::ARGB8888;
use super::lit::{self, Lit};
use super::looks::{self, GivenUp};
use super::uapi::{self, ModeInfo};
use crate::desktop::monitors::screens;
use crate::devices::edid;
use crate::log::Level;
use crate::modes::{Mode, Wish};

/// The sizes a table of colours is believed to have.
const COLOURS: std::ops::RangeInclusive<usize> = 2..=65_536;

#[derive(Debug, Clone)]
pub struct Plan {
    /// The connector's name, `eDP-2`.
    pub name: String,
    /// Who the display says it is.
    pub id: MonitorId,
    pub internal: bool,
    pub mode: ModeInfo,
    /// The one it has while the user chose none.
    pub usual: ModeInfo,
    /// What the display offers.
    pub modes: Vec<Mode>,
    pub feed: Feed,
    pub pipe: Pipe,
    /// The layouts the plane scans out.
    pub modifiers: Vec<u64>,
    /// How large the cursor plane's buffers are, where the way has one.
    pub cursor_size: Option<(u32, u32)>,
    /// The display's refresh rate can follow the pictures shown (VRR).
    pub vrr_capable: bool,
    /// How many entries the CRTC's table of colours has, where it has one.
    pub colours: Option<usize>,
    /// The card takes atomic flips that tear.
    pub tears: bool,
}

impl Plan {
    /// Whether it is to be in a mode the user chose.
    pub fn chosen(&self) -> bool {
        self.mode != self.usual
    }
}

/// The modes the user wants, and those of a connector that were tried and
/// not taken.
#[derive(Debug, Default)]
pub struct Wanted {
    pub wishes: Vec<Wish>,
    pub refused: Vec<(u32, ModeInfo)>,
}

fn failed(what: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("display: {what}"))
}

fn property(all: &[Property], name: &str) -> Option<(u32, u64)> {
    let found = all.iter().find(|p| p.name == name)?;
    Some((found.id, found.value))
}

fn needed(all: &[Property], name: &str) -> io::Result<u32> {
    let found = property(all, name);
    found
        .map(|p| p.0)
        .ok_or_else(|| failed(format!("no property {name}")))
}

fn connectors(card: &Card, ids: &[u32], probe: bool) -> io::Result<Vec<Connector>> {
    ids.iter().map(|&id| card.connector(id, probe)).collect()
}

/// Where the names of monitors' makers are listed.
const MAKERS: &str = "/usr/share/hwdata/pnp.ids";

/// Who the display on a connector says it is; one that says nothing is
/// itself by its connector.
fn identity(card: &Card, properties: &[Property], name: &str, makers: &str) -> MonitorId {
    let edid = property(properties, "EDID").filter(|p| p.1 != 0);
    let read = edid.and_then(|p| card.blob(p.1 as u32).ok());
    let found = read.and_then(|bytes| edid::identity(&bytes, makers));
    found.unwrap_or_else(|| MonitorId::new("unknown", name, ""))
}

fn plane_props(all: &[Property]) -> io::Result<PlaneProps> {
    let four = |names: [&str; 4]| -> io::Result<[u32; 4]> {
        let mut ids = [0; 4];
        for (id, name) in ids.iter_mut().zip(names) {
            *id = needed(all, name)?;
        }
        Ok(ids)
    };
    Ok(PlaneProps {
        framebuffer: needed(all, "FB_ID")?,
        crtc: needed(all, "CRTC_ID")?,
        source: four(["SRC_X", "SRC_Y", "SRC_W", "SRC_H"])?,
        place: four(["CRTC_X", "CRTC_Y", "CRTC_W", "CRTC_H"])?,
    })
}

/// A small plane and what is set on it; `None` if it will not say, which
/// leaves what it would show to the picture.
fn overlay(card: &Card, plane: u32) -> Option<Overlay> {
    let all = card.properties(plane, uapi::OBJECT_PLANE);
    let props = all.and_then(|all| plane_props(&all));
    props.ok().map(|props| Overlay { plane, props })
}

/// What of this card to show on: every connector with a display, or only the
/// one named, the built-in panel first, each in the mode `wanted` or else its
/// usual one. Those of `kept` stay on their CRTCs.
/// With `probe` the displays are looked at anew. Beside the plans comes what
/// every connector said.
pub fn plans(
    card: &Card,
    named: Option<&str>,
    kept: &[Feed],
    wanted: &Wanted,
    probe: bool,
) -> io::Result<(Vec<Connector>, Vec<Plan>)> {
    card.use_atomic()?;
    let (crtcs, ids) = card.resources()?;
    let all = connectors(card, &ids, probe)?;
    let shown = choose::shown(&all, named);
    let planes = card.planes()?;
    let feeds = choose::assign(&shown, &crtcs, &planes, kept, XRGB8888);
    let makers = std::fs::read_to_string(MAKERS).unwrap_or_default();
    let mut found: Vec<Plan> = Vec::new();
    for connector in &shown {
        let Some(&feed) = feeds.iter().find(|f| f.connector == connector.id) else {
            crate::log!(Level::Warn, "{}: no CRTC left for it", connector.name());
            continue;
        };
        let taken: Vec<u32> = found.iter().flat_map(|p| p.pipe.small_planes()).collect();
        let cursor = choose::cursor_plane(&planes, feed.crtc, ARGB8888, &taken);
        let above = choose::overlay_plane(&planes, feed.crtc, ARGB8888, &taken);
        let mut made = plan(card, connector, (feed, crtcs[feed.crtc]), wanted, &makers)?;
        made.pipe.pointer = cursor.and_then(|plane| overlay(card, plane));
        made.pipe.above = above.and_then(|plane| overlay(card, plane));
        let size = made.pipe.pointer.and_then(|_| card.cursor_size());
        made.cursor_size = size;
        found.push(made);
    }
    Ok((all, found))
}

fn plan(
    card: &Card,
    connector: &Connector,
    (feed, crtc): (Feed, u32),
    wanted: &Wanted,
    makers: &str,
) -> io::Result<Plan> {
    let of_connector = card.properties(connector.id, uapi::OBJECT_CONNECTOR)?;
    let of_crtc = card.properties(crtc, uapi::OBJECT_CRTC)?;
    let of_plane = card.properties(feed.plane, uapi::OBJECT_PLANE)?;
    let formats = property(&of_plane, "IN_FORMATS").map(|p| p.1);
    let blob = formats.ok_or_else(|| failed("the plane lists no layouts"))?;
    let modifiers = choose::modifiers(&card.blob(blob as u32)?, XRGB8888);
    let pipe = Pipe {
        connector: connector.id,
        crtc,
        plane: feed.plane,
        connector_crtc: needed(&of_connector, "CRTC_ID")?,
        active: needed(&of_crtc, "ACTIVE")?,
        mode: needed(&of_crtc, "MODE_ID")?,
        plane_props: plane_props(&of_plane)?,
        in_fence: property(&of_plane, "IN_FENCE_FD").map(|p| p.0),
        vrr: property(&of_crtc, "VRR_ENABLED").map(|p| p.0),
        colours: property(&of_crtc, "GAMMA_LUT").map(|p| p.0),
        pointer: None,
        above: None,
    };
    let capable = property(&of_connector, "vrr_capable").is_some_and(|p| p.1 != 0);
    let entries = property(&of_crtc, "GAMMA_LUT_SIZE").map(|p| p.1 as usize);
    let connector_name = connector.name();
    let name = MonitorName {
        id: identity(card, &of_connector, &connector_name, makers),
        connector: connector_name,
    };
    let wish = screens::of(&wanted.wishes, |w| &w.name, &name);
    let refused = wanted.refused.iter().filter(|r| r.0 == connector.id);
    let refused: Vec<ModeInfo> = refused.map(|r| r.1).collect();
    let offer = choose::offer(connector, wish, &refused).ok_or_else(|| failed("no mode"))?;
    Ok(Plan {
        name: name.connector,
        id: name.id,
        internal: connector.internal(),
        mode: offer.mode,
        usual: offer.usual,
        modes: offer.all,
        feed,
        pipe,
        modifiers,
        cursor_size: None,
        vrr_capable: capable && pipe.vrr.is_some(),
        colours: entries.filter(|n| pipe.colours.is_some() && COLOURS.contains(n)),
        tears: card.has(uapi::CAP_ATOMIC_ASYNC_PAGE_FLIP),
    })
}

/// What is lit on the card now.
fn lit(card: &Card) -> io::Result<Lit> {
    let (crtcs, connectors) = card.resources()?;
    let mut found = Lit::default();
    let held = |all: &[Property], name| property(all, name).unwrap_or((0, 0));
    for plane in card.planes()? {
        let all = card.properties(plane.id, uapi::OBJECT_PLANE)?;
        found.planes.push(lit::Plane {
            id: plane.id,
            framebuffer: held(&all, "FB_ID"),
            crtc: held(&all, "CRTC_ID"),
        });
    }
    for id in crtcs {
        let all = card.properties(id, uapi::OBJECT_CRTC)?;
        found.crtcs.push(lit::Crtc {
            id,
            active: held(&all, "ACTIVE"),
            mode: held(&all, "MODE_ID"),
        });
    }
    for id in connectors {
        let all = card.properties(id, uapi::OBJECT_CONNECTOR)?;
        let (property, crtc) = held(&all, "CRTC_ID");
        found.connectors.push(lit::Connector { id, property, crtc });
    }
    Ok(found)
}

/// Whatever is lit on the card besides what the `keep` pipes use.
pub fn others(card: &Card, keep: &[Pipe]) -> io::Result<Vec<Other>> {
    Ok(lit::others(&lit(card)?, keep))
}

/// The cards of the machine, in order.
fn cards() -> io::Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = std::fs::read_dir("/dev/dri")?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str());
            name.is_some_and(|n| n.starts_with("card"))
        })
        .collect();
    found.sort();
    Ok(found)
}

/// Opens the card to show on: the one at `device`, else one with a built-in
/// panel, else the first with a display; with what to show on there.
pub fn find(
    device: Option<&Path>,
    connector: Option<&str>,
) -> io::Result<(PathBuf, Card, Vec<Plan>)> {
    let paths = match device {
        Some(path) => vec![path.to_path_buf()],
        None => cards()?,
    };
    let internal = |plans: &[Plan]| plans.iter().any(|p| p.internal);
    let mut best: Option<(PathBuf, Card, Vec<Plan>)> = None;
    let mut why = failed("no card");
    for path in paths {
        let found = Card::open(&path).and_then(|card| {
            let (all, plans) = plans(&card, connector, &[], &Wanted::default(), true)?;
            let said = looks::said(&all, &GivenUp::default());
            crate::log!(Level::Info, "{}: {said}", path.display());
            Ok((card, plans))
        });
        match found {
            Ok((_, plans)) if plans.is_empty() => {
                why = failed(format!("{}: nothing connected", path.display()));
            }
            Ok((card, plans)) => {
                if best
                    .as_ref()
                    .is_none_or(|b| internal(&plans) && !internal(&b.2))
                {
                    best = Some((path, card, plans));
                }
            }
            Err(error) => why = failed(format!("{}: {error}", path.display())),
        }
    }
    best.ok_or(why)
}
