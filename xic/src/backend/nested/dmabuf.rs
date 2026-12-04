//! What the host says about the dmabufs it takes (`zwp_linux_dmabuf_v1`
//! default feedback): the GPU it renders with and the format modifiers of
//! the pixel format we draw.

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;

use crate::backend::drm_node::DrmNode;

/// `DRM_FORMAT_XRGB8888`.
pub const XRGB8888: u32 = 0x3432_5258;
/// A modifier meaning "ask the driver": not one we can draw in.
const INVALID: u64 = 0x00ff_ffff_ffff_ffff;
/// An entry of the format table: format, padding, modifier.
const ENTRY: usize = 16;
/// The most entries of a table; indices into it have 16 bits.
const MOST_ENTRIES: usize = 1 << 16;

#[derive(Debug, Default)]
pub struct Feedback {
    /// Format and modifier, by table index.
    table: Vec<(u32, u64)>,
    pub device: Option<DrmNode>,
    /// Modifiers the host takes `XRGB8888` in.
    pub modifiers: Vec<u64>,
}

impl Feedback {
    /// Reads the format table the host shared.
    pub fn table(&mut self, fd: OwnedFd, size: u32) -> io::Result<()> {
        let length = (size as usize).min(MOST_ENTRIES * ENTRY);
        let mut bytes = vec![0; length - length % ENTRY];
        File::from(fd).read_exact_at(&mut bytes, 0)?;
        let (entries, _) = bytes.as_chunks::<ENTRY>();
        self.table = entries
            .iter()
            .map(|entry| {
                let [a, b, c, d, _, _, _, _, rest @ ..] = *entry;
                (u32::from_ne_bytes([a, b, c, d]), u64::from_ne_bytes(rest))
            })
            .collect();
        // A new table starts the feedback anew.
        self.modifiers.clear();
        Ok(())
    }

    /// The entries one tranche names, as 16-bit indices.
    pub fn formats(&mut self, indices: &[u8]) {
        let (indices, _) = indices.as_chunks();
        for &index in indices {
            let index = usize::from(u16::from_ne_bytes(index));
            if let Some(&(format, modifier)) = self.table.get(index)
                && format == XRGB8888
                && modifier != INVALID
                && !self.modifiers.contains(&modifier)
            {
                self.modifiers.push(modifier);
            }
        }
    }
}

/// The modifiers both sides can use.
pub fn common(host: &[u64], gpu: &[u64]) -> Vec<u64> {
    host.iter().copied().filter(|m| gpu.contains(m)).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::backend::shm;

    fn table(entries: &[(u32, u64)]) -> (OwnedFd, u32) {
        let length = (entries.len() * ENTRY) as u64;
        let fd = shm::anonymous(length).unwrap();
        let mut file = File::from(fd.try_clone().unwrap());
        for &(format, modifier) in entries {
            file.write_all(&format.to_ne_bytes()).unwrap();
            file.write_all(&[0; 4]).unwrap();
            file.write_all(&modifier.to_ne_bytes()).unwrap();
        }
        (fd, length as u32)
    }

    fn indices(list: &[u16]) -> Vec<u8> {
        list.iter().flat_map(|i| i.to_ne_bytes()).collect()
    }

    #[test]
    fn accepts_the_modifiers_of_our_format_that_tranches_name() {
        let (fd, size) = table(&[(XRGB8888, 5), (1, 6), (XRGB8888, 0), (XRGB8888, 7)]);
        let mut feedback = Feedback::default();
        feedback.table(fd, size).unwrap();
        feedback.formats(&indices(&[1, 2, 0]));
        feedback.formats(&indices(&[0]));
        assert_eq!(feedback.modifiers, [0, 5]);
    }

    #[test]
    fn rejects_implicit_modifiers_unknown_indices_and_short_tables() {
        let (fd, size) = table(&[(XRGB8888, INVALID)]);
        let mut feedback = Feedback::default();
        feedback.table(fd, size).unwrap();
        feedback.formats(&indices(&[0, 9]));
        feedback.formats(&[0]);
        assert!(feedback.modifiers.is_empty());
        let (fd, _) = table(&[(XRGB8888, 0)]);
        assert!(feedback.table(fd, 64).is_err());
    }

    #[test]
    fn only_modifiers_both_sides_know_are_used() {
        assert_eq!(common(&[5, 0, 7], &[7, 5]), [5, 7]);
        assert!(common(&[1], &[2]).is_empty());
    }
}
