//! The hardware as sysfs and udev describe it (pure): displays and input
//! devices read from their attributes, and the messages that say something
//! changed. Reading sysfs and the netlink socket are `backend/udev`.

pub mod display;
pub mod edid;
pub mod input;
pub mod uevent;

use crate::session::Device;

/// A device number as sysfs writes it, `226:1`.
pub fn number(text: &str) -> Option<Device> {
    let (major, minor) = text.trim().split_once(':')?;
    Some(Device {
        major: major.parse().ok()?,
        minor: minor.parse().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_device_number_and_rejects_anything_else() {
        let card = Device {
            major: 226,
            minor: 2,
        };
        assert_eq!(number("226:2\n"), Some(card));
        for bad in ["", "226", "226:", ":2", "a:b", "226:2:1", "-1:0"] {
            assert_eq!(number(bad), None, "{bad:?}");
        }
    }
}
