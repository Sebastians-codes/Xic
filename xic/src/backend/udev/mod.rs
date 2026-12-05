//! The hardware there is, read from sysfs, and the messages saying it
//! changed.

mod monitor;

use std::fs;
use std::path::Path;

pub use monitor::Monitor;

use crate::devices::display::{self, Card};
use crate::devices::input::{self, Bits, Capabilities, Input};
use crate::devices::number;

/// What a file under sysfs says, trimmed; empty if it cannot be read.
fn said(path: &Path) -> String {
    fs::read_to_string(path).map_or_else(|_| String::new(), |s| s.trim().to_owned())
}

/// The names in a directory, in order.
fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    // By number where the names end in one.
    names.sort_by_key(|n| {
        (
            n.trim_end_matches(|c: char| c.is_ascii_digit()).len(),
            n.len(),
            n.clone(),
        )
    });
    names
}

/// The graphics cards under `sys`, usually `/sys`.
pub fn cards(sys: &Path) -> Vec<Card> {
    let class = sys.join("class/drm");
    let all = names(&class);
    let card = |name: &String| {
        let at = class.join(name);
        let device = number(&said(&at.join("dev")))?;
        let driver = fs::read_link(at.join("device/driver")).ok();
        let driver = driver.and_then(|d| Some(d.file_name()?.to_str()?.to_owned()));
        let connectors = all.iter().filter_map(|n| {
            let connector = display::connector_of(n, name)?;
            let at = class.join(n);
            let status = said(&at.join("status"));
            Some(display::connector(
                connector,
                &status,
                &said(&at.join("modes")),
            ))
        });
        Some(Card {
            name: name.clone(),
            device,
            driver: driver.unwrap_or_default(),
            boot: said(&at.join("device/boot_vga")) == "1",
            connectors: connectors.collect(),
        })
    };
    all.iter()
        .filter(|n| display::is_card(n))
        .filter_map(card)
        .collect()
}

/// The input devices under `sys`.
pub fn inputs(sys: &Path) -> Vec<Input> {
    let class = sys.join("class/input");
    let input = |node: &String| {
        let at = class.join(node);
        let device = number(&said(&at.join("dev")))?;
        let bits = |file: &str| Bits::parse(&said(&at.join("device").join(file)));
        let capabilities = Capabilities {
            events: bits("capabilities/ev")?,
            keys: bits("capabilities/key")?,
            relative: bits("capabilities/rel")?,
            absolute: bits("capabilities/abs")?,
            properties: bits("properties")?,
        };
        Some(Input {
            node: node.clone(),
            device,
            name: said(&at.join("device/name")),
            what: input::classify(&capabilities),
        })
    };
    let events = names(&class).into_iter().filter(|n| n.starts_with("event"));
    events.filter_map(|n| input(&n)).collect()
}

#[cfg(test)]
mod tests;
