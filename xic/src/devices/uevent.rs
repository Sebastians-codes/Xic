//! A device message from the kernel or from udevd, and what it says.

use crate::session::Device;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Add,
    Remove,
    Change,
    /// Bound, moved and the like.
    Other,
}

/// What a message says of one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uevent {
    pub action: Action,
    /// Under `/sys`.
    pub path: String,
    pub subsystem: String,
    pub device: Option<Device>,
    /// The device node, as `input/event3`.
    pub node: String,
    /// A graphics card says its connectors changed.
    pub hotplug: bool,
}

/// What udevd begins its messages with, and the number that follows.
const UDEV: &[u8] = b"libudev\0";
const MAGIC: u32 = 0xfeed_cafe;

/// The `KEY=VALUE` strings of a message of either sender; `None` if it is
/// neither's.
fn properties(message: &[u8]) -> Option<&[u8]> {
    if message.starts_with(UDEV) {
        let word = |at: usize| -> Option<u32> {
            let bytes = message.get(at..at + 4)?;
            Some(u32::from_ne_bytes(bytes.try_into().ok()?))
        };
        if word(8)? != MAGIC.to_be() {
            return None;
        }
        let (from, length) = (word(16)? as usize, word(20)? as usize);
        return message.get(from..from.checked_add(length)?);
    }
    // The kernel's begins `action@path`.
    let end = message.iter().position(|&b| b == 0)?;
    message[..end].contains(&b'@').then(|| &message[end + 1..])
}

pub fn parse(message: &[u8]) -> Option<Uevent> {
    let mut found = Uevent {
        action: Action::Other,
        path: String::new(),
        subsystem: String::new(),
        device: None,
        node: String::new(),
        hotplug: false,
    };
    let (mut major, mut minor) = (None, None);
    for one in properties(message)?.split(|&b| b == 0) {
        let Some((key, value)) = std::str::from_utf8(one)
            .ok()
            .and_then(|o| o.split_once('='))
        else {
            continue;
        };
        match key {
            "ACTION" => {
                found.action = match value {
                    "add" => Action::Add,
                    "remove" => Action::Remove,
                    "change" => Action::Change,
                    _ => Action::Other,
                }
            }
            "DEVPATH" => found.path = value.to_owned(),
            "SUBSYSTEM" => found.subsystem = value.to_owned(),
            "DEVNAME" => found.node = value.trim_start_matches("/dev/").to_owned(),
            "HOTPLUG" => found.hotplug = value == "1",
            "MAJOR" => major = value.parse().ok(),
            "MINOR" => minor = value.parse().ok(),
            _ => {}
        }
    }
    found.device = major
        .zip(minor)
        .map(|(major, minor)| Device { major, minor });
    (!found.path.is_empty() && !found.subsystem.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests;
