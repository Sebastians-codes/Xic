//! What xic offers clients to share with it as dmabufs: the GPU it renders
//! on and the format modifiers that GPU samples, with the table the feedback
//! points into.

use std::io;
use std::os::fd::OwnedFd;

use crate::backend::drm_node::DrmNode;
use crate::backend::shm;
use crate::surface::dmabuf::Offered;

/// Format, padding, modifier.
const ENTRY: usize = 16;

#[derive(Debug)]
pub struct Offer {
    /// The renderer's DRM node, as a device number.
    pub device: u64,
    pub formats: Vec<Offered>,
    table: OwnedFd,
}

impl Offer {
    pub fn new(node: DrmNode, mut formats: Vec<Offered>) -> io::Result<Self> {
        // Tranches name entries with 16 bits.
        formats.truncate(usize::from(u16::MAX));
        let mut entries = Vec::with_capacity(formats.len() * ENTRY);
        for format in &formats {
            entries.extend_from_slice(&format.fourcc.to_ne_bytes());
            entries.extend_from_slice(&[0; 4]);
            entries.extend_from_slice(&format.modifier.to_ne_bytes());
        }
        // Every client is handed this one: sealed, so none can change it
        // under the others.
        let table = shm::sealed(&entries)?;
        Ok(Offer {
            device: node.device(),
            formats,
            table,
        })
    }

    /// The format table, to hand to a client, and its length.
    pub fn table(&self) -> io::Result<(OwnedFd, u32)> {
        let length = self.formats.len() * ENTRY;
        Ok((self.table.try_clone()?, length as u32))
    }

    /// The one tranche: every entry, as 16-bit indices.
    pub fn indices(&self) -> Vec<u8> {
        let count = self.formats.len() as u16;
        (0..count).flat_map(u16::to_ne_bytes).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::unix::fs::FileExt;

    use super::*;
    use crate::surface::dmabuf::{ARGB, XRGB};

    /// Every client is handed the same memory: none may shrink it under the
    /// others, who map it, or write in it.
    #[test]
    fn the_table_cannot_be_changed_by_whoever_is_handed_it() {
        let node = DrmNode { major: 1, minor: 2 };
        let formats = vec![Offered {
            fourcc: XRGB,
            modifier: 0,
            planes: 1,
            drawable: false,
        }];
        let offer = Offer::new(node, formats).unwrap();
        let file = File::from(offer.table().unwrap().0);
        assert!(file.set_len(0).is_err(), "shrunk");
        assert!(file.set_len(4096).is_err(), "grown");
        assert!(file.write_at(&[1], 0).is_err(), "written");
        assert_eq!(file.metadata().unwrap().len(), 16);
    }

    #[test]
    fn the_table_holds_each_format_and_the_tranche_names_them_all() {
        let node = DrmNode {
            major: 226,
            minor: 129,
        };
        let offered = |fourcc, modifier| Offered {
            fourcc,
            modifier,
            planes: 1,
            drawable: false,
        };
        let offer = Offer::new(node, vec![offered(XRGB, 0), offered(ARGB, 5)]).unwrap();
        assert_eq!(DrmNode::from_device(offer.device), node);
        let (fd, length) = offer.table().unwrap();
        assert_eq!(length, 32);
        let mut bytes = [0; 32];
        File::from(fd).read_exact_at(&mut bytes, 0).unwrap();
        assert_eq!(bytes[..4], XRGB.to_ne_bytes());
        assert_eq!(bytes[16..20], ARGB.to_ne_bytes());
        assert_eq!(bytes[24..32], 5_u64.to_ne_bytes());
        assert_eq!(
            offer.indices(),
            [0_u16.to_ne_bytes(), 1_u16.to_ne_bytes()].concat()
        );
    }
}
