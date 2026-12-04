//! Naming a DRM device: its device number, from a `/dev/dri` path or as the
//! host compositor sends it.

use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrmNode {
    pub major: u64,
    pub minor: u64,
}

impl DrmNode {
    /// Splits a Linux `dev_t`.
    pub fn from_device(device: u64) -> Self {
        DrmNode {
            major: ((device >> 8) & 0xfff) | ((device >> 32) & 0xffff_f000),
            minor: (device & 0xff) | ((device >> 12) & 0xffff_ff00),
        }
    }

    /// Joins the numbers into a Linux `dev_t`.
    pub fn device(self) -> u64 {
        (self.major & 0xfff) << 8
            | (self.major & 0xffff_f000) << 32
            | (self.minor & 0xff)
            | (self.minor & 0xffff_ff00) << 12
    }

    /// The node a device file stands for.
    pub fn of(path: &Path) -> io::Result<Self> {
        let metadata = std::fs::metadata(path)?;
        if !metadata.file_type().is_char_device() {
            return Err(io::Error::other("not a device"));
        }
        Ok(Self::from_device(metadata.rdev()))
    }
}

impl std::fmt::Display for DrmNode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.major, self.minor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_device_numbers() {
        let node = DrmNode::from_device(0xe280);
        assert_eq!(
            node,
            DrmNode {
                major: 226,
                minor: 128
            }
        );
        assert_eq!(node.to_string(), "226:128");
        // The high bits of both halves.
        let wide = DrmNode::from_device(0x0000_1000_0010_0001);
        assert_eq!(
            wide,
            DrmNode {
                major: 0x1000,
                minor: 0x101
            }
        );
    }

    #[test]
    fn numbers_join_back_into_the_device() {
        for device in [0, 0xe281, 0x0000_1000_0010_0001, u64::from(u32::MAX)] {
            assert_eq!(DrmNode::from_device(device).device(), device);
        }
    }

    #[test]
    fn accepts_a_device_file_and_rejects_other_files() {
        let null = DrmNode::of(Path::new("/dev/null")).unwrap();
        assert_eq!(null, DrmNode { major: 1, minor: 3 });
        assert!(DrmNode::of(Path::new("/proc/self/exe")).is_err());
        assert!(DrmNode::of(Path::new("/dev/dri/absent")).is_err());
    }
}
