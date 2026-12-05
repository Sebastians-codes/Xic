//! What on a card to show on: the connector, its mode, the CRTC and plane to
//! feed it and the properties to set. Only asks; any holder of the card's
//! descriptor may, whoever is its master.

use std::io;
use std::path::{Path, PathBuf};

use super::XRGB8888;
use super::atomic::{Other, Pipe, PlaneProps};
use super::card::{Card, Property};
use super::choose::{self, Connector};
use super::uapi::{self, ModeInfo};

#[derive(Debug)]
pub struct Plan {
    /// The connector's name, `eDP-2`.
    pub name: String,
    pub internal: bool,
    pub mode: ModeInfo,
    pub pipe: Pipe,
    /// The layouts the plane scans out.
    pub modifiers: Vec<u64>,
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

fn connectors(card: &Card, ids: &[u32]) -> io::Result<Vec<Connector>> {
    ids.iter().map(|&id| card.connector(id)).collect()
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

/// What to show on, of this card: on the connector named, or the best.
pub fn plan(card: &Card, named: Option<&str>) -> io::Result<Plan> {
    card.use_atomic()?;
    let (crtcs, ids) = card.resources()?;
    let all = connectors(card, &ids)?;
    let connector = choose::connector(&all, named).ok_or_else(|| failed("nothing connected"))?;
    let mode = choose::mode(&connector.modes).ok_or_else(|| failed("no mode"))?;
    let index = choose::crtc(connector, &crtcs).ok_or_else(|| failed("no CRTC for it"))?;
    let planes = card.planes()?;
    let plane = choose::plane(&planes, index, XRGB8888).ok_or_else(|| failed("no plane"))?;
    let of_connector = card.properties(connector.id, uapi::OBJECT_CONNECTOR)?;
    let of_crtc = card.properties(crtcs[index], uapi::OBJECT_CRTC)?;
    let of_plane = card.properties(plane.id, uapi::OBJECT_PLANE)?;
    let formats = property(&of_plane, "IN_FORMATS").map(|p| p.1);
    let blob = formats.ok_or_else(|| failed("the plane lists no layouts"))?;
    let modifiers = choose::modifiers(&card.blob(blob as u32)?, XRGB8888);
    let pipe = Pipe {
        connector: connector.id,
        crtc: crtcs[index],
        plane: plane.id,
        connector_crtc: needed(&of_connector, "CRTC_ID")?,
        active: needed(&of_crtc, "ACTIVE")?,
        mode: needed(&of_crtc, "MODE_ID")?,
        plane_props: plane_props(&of_plane)?,
        in_fence: property(&of_plane, "IN_FENCE_FD").map(|p| p.0),
    };
    Ok(Plan {
        name: connector.name(),
        internal: matches!(connector.kind.0, 7 | 14 | 16),
        mode,
        pipe,
        modifiers,
    })
}

/// Whatever is lit on the card besides what `pipe` uses.
pub fn others(card: &Card, pipe: &Pipe) -> io::Result<Vec<Other>> {
    let (crtcs, connectors) = card.resources()?;
    let mut found = Vec::new();
    for plane in card.planes()? {
        let all = card.properties(plane.id, uapi::OBJECT_PLANE)?;
        let lit = property(&all, "FB_ID").zip(property(&all, "CRTC_ID"));
        if let Some(((fb, shown), (crtc, _))) = lit
            && shown != 0
            && plane.id != pipe.plane
        {
            found.push(Other::Plane(plane.id, fb, crtc));
        }
    }
    for &id in crtcs.iter().filter(|&&id| id != pipe.crtc) {
        let all = card.properties(id, uapi::OBJECT_CRTC)?;
        if let Some((active, 1)) = property(&all, "ACTIVE") {
            found.push(Other::Crtc(id, active, needed(&all, "MODE_ID")?));
        }
    }
    for &id in connectors.iter().filter(|&&id| id != pipe.connector) {
        let all = card.properties(id, uapi::OBJECT_CONNECTOR)?;
        if let Some((crtc, 1..)) = property(&all, "CRTC_ID") {
            found.push(Other::Connector(id, crtc));
        }
    }
    Ok(found)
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
/// panel, else the first with a display.
pub fn find(device: Option<&Path>, connector: Option<&str>) -> io::Result<(PathBuf, Card, Plan)> {
    let paths = match device {
        Some(path) => vec![path.to_path_buf()],
        None => cards()?,
    };
    let mut best: Option<(PathBuf, Card, Plan)> = None;
    let mut why = failed("no card");
    for path in paths {
        let found = Card::open(&path).and_then(|card| {
            let plan = plan(&card, connector)?;
            Ok((card, plan))
        });
        match found {
            Ok((card, plan)) => {
                if best.as_ref().is_none_or(|b| plan.internal && !b.2.internal) {
                    best = Some((path, card, plan));
                }
            }
            Err(error) => why = failed(format!("{}: {error}", path.display())),
        }
    }
    best.ok_or(why)
}
