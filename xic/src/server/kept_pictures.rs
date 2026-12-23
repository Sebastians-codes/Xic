//! Pictures xic took itself, kept for as long as a screenshot is picked from
//! them, and the digits drawn over them: shown like a surface's pixels, under
//! names no client's surface has. Each lies in memory of its own, which can be
//! handed to the program that saves it, unless the GPU keeps it.

use std::io;

use super::ClientId;
use super::shared::Shared;
use crate::backend::shm::Mapping;
use crate::render::scene::{Shown, SurfaceKey};
use crate::surface::{HISTORY, SurfaceId, Transform};
use layout::{Rect, Size};

/// The client of the keys: no client ever gets this one, nor do the cursors.
const KEPT: u32 = u32::MAX - 1;

#[derive(Debug)]
pub struct Kept {
    named: u32,
    pub size: Size,
    /// Nothing is seen through it, whatever its pixels say.
    opaque: bool,
    pub memory: Mapping,
}

#[derive(Debug, Default)]
pub struct KeptPictures {
    list: Vec<Kept>,
    /// How many there ever were: a name is never used again, so that nobody
    /// takes a new picture for one it has seen.
    named: u32,
}

/// A picture of xic's own.
pub struct Own<'a> {
    pub width: i32,
    pub height: i32,
    pub opaque: bool,
    pub pixels: &'a [u32],
}

impl KeptPictures {
    /// Keeps `words`, rows of `size`; how a scene shows all of it.
    pub fn keep(&mut self, size: Size, opaque: bool, words: &[u32]) -> io::Result<Shown> {
        let length = size.w.max(0) as usize * size.h.max(0) as usize;
        let words = words.get(..length).ok_or(io::ErrorKind::InvalidInput)?;
        let memory = Mapping::holding(words)?;
        let shown = self.name(size);
        self.list.push(Kept {
            named: self.named,
            size,
            opaque,
            memory,
        });
        Ok(shown)
    }

    /// How a scene shows all of a picture of `size` that the GPU keeps: only
    /// its name is from here.
    pub fn name(&mut self, size: Size) -> Shown {
        self.named = self.named.wrapping_add(1);
        Shown {
            key: SurfaceKey {
                client: ClientId::made(KEPT),
                surface: SurfaceId::made(self.named),
            },
            source: [0, 0, size.w << 8, size.h << 8],
            transform: Transform::default(),
            version: 0,
            recent: [Rect::default(); HISTORY],
        }
    }

    pub fn of(&self, key: SurfaceKey) -> Option<&Kept> {
        let ours = key.client == ClientId::made(KEPT);
        let named = ours.then(|| key.surface.index())?;
        self.list.iter().find(|k| k.named == named)
    }

    pub fn clear(&mut self) {
        self.list = Vec::new();
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

impl Shared {
    /// The picture of ours that `key` names, if it names one.
    pub fn own_picture(&self, key: SurfaceKey) -> Option<Own<'_>> {
        if let Some(cursor) = self.cursor_pictures.of(key) {
            return Some(Own {
                width: cursor.width,
                height: cursor.height,
                opaque: false,
                pixels: &cursor.pixels,
            });
        }
        let kept = self.kept_pictures.of(key)?;
        Some(Own {
            width: kept.size.w,
            height: kept.size.h,
            opaque: kept.opaque,
            pixels: kept.memory.words(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_found_by_its_name_until_all_go_and_no_name_comes_again() {
        let mut kept = KeptPictures::default();
        let size = Size { w: 2, h: 1 };
        let first = kept.keep(size, true, &[1, 2]).unwrap();
        assert_eq!(kept.of(first.key).unwrap().memory.words(), [1, 2]);
        kept.clear();
        assert!(kept.of(first.key).is_none());
        let second = kept.keep(size, true, &[3, 4]).unwrap();
        assert_ne!(first.key, second.key);
        assert!(kept.of(first.key).is_none());
    }

    #[test]
    fn rejects_fewer_words_than_the_size_has() {
        let mut kept = KeptPictures::default();
        assert!(kept.keep(Size { w: 2, h: 2 }, true, &[0; 3]).is_err());
        assert!(kept.is_empty());
    }
}
