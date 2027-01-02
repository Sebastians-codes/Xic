//! The picture in front of a file of shots, the picture editor beside this program: what comes of all
//! its layers, as a PNG, for those who only want to show it. It stands where it does whatever the
//! version of the file is.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

pub const MARK: &[u8] = b"shots\0\r\n";
/// The mark, its version, how wide and high what comes of it is, and how long the picture is.
const HEAD: usize = MARK.len() + 4 * 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Front {
    /// How large the picture is when it is saved: the one in front may be smaller.
    pub size: (u32, u32),
    /// Where in the file the PNG is.
    pub at: Range<u64>,
}

impl Front {
    /// `None` for a file that is none, or was cut off in it.
    pub fn of(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let mut head = [0; HEAD];
        file.read_exact(&mut head).ok()?;
        let numbers = head.strip_prefix(MARK)?.as_chunks::<4>().0;
        let &[_, w, h, long] = numbers else { return None };
        let [w, h, long] = [w, h, long].map(u32::from_le_bytes);
        let at = HEAD as u64..HEAD as u64 + u64::from(long);
        let is_whole = file.seek(SeekFrom::End(0)).ok()? >= at.end;
        (is_whole && w > 0 && h > 0 && long > 0).then_some(Self { size: (w, h), at })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::process::Command;

    use super::*;

    /// A file as shots writes it, of something that is so large: in front a picture of 90 by 40 that
    /// is red, and after it a green one, which is what was opened in it.
    pub fn file(size: (u32, u32)) -> Vec<u8> {
        let png = |color: &str| {
            let mut command = Command::new("ffmpeg");
            command.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"]);
            command.arg(format!("color={color}:s=90x40"));
            command.args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "pipe:1"]);
            command.output().expect("ffmpeg").stdout
        };
        let (front, opened) = (png("red"), png("green"));
        let numbers = [1, size.0, size.1, front.len() as u32].map(u32::to_le_bytes).concat();
        [MARK, &numbers, &front, b"the rest", &opened].concat()
    }

    #[test]
    fn it_is_found_and_only_where_it_is_whole() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/front");
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.shots");
        let whole = file((4000, 1778));
        std::fs::write(&path, &whole).unwrap();
        let front = Front::of(&path).unwrap();
        assert_eq!(front.size, (4000, 1778));
        let png = &whole[front.at.start as usize..front.at.end as usize];
        assert!(png.starts_with(b"\x89PNG") && png.ends_with(b"IEND\xaeB\x60\x82"));
        for end in [0, 7, HEAD - 1, HEAD, front.at.end as usize - 1] {
            std::fs::write(&path, &whole[..end]).unwrap();
            assert_eq!(Front::of(&path), None, "{end}");
        }
        for (at, byte) in [(0, b'S'), (MARK.len() + 7, 1)] {
            let mut other = whole.clone();
            other[at] = byte;
            std::fs::write(&path, &other).unwrap();
            assert_ne!(Front::of(&path).map(|front| front.size), Some((4000, 1778)));
        }
    }
}
