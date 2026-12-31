//! What is cut or being dragged is paler where it lies. A terminal shows a picture as it is, so
//! each of those in view has a paler one made of it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use qxtui::core::{Cancel, Picture, Ui};
use qxtui::terminal::pictures::{Colors, Format, Still};
use qxtui::{Color, Size};

use super::image::{Image, rgb};
use super::kept::{Most, trim};
use super::paint::{PALE, solid};
use super::{Files, Msg, thumbs, views};
use crate::preview::{Edge, Thumbs};

const KEPT: Most = Most { count: 300, bytes: 32 << 20 };

/// Jobs that share the work.
const JOBS: usize = 4;

struct Held {
    /// What was asked for last; `None`: its picture is another one since.
    of: Option<thumbs::Of>,
    made: Option<(Picture, Size)>,
    /// When it was last in view, by [`Pales::turn`].
    seen: u64,
}

impl Held {
    fn bytes(&self) -> usize {
        self.made.as_ref().map_or(0, |(_, size)| 4 * (size.w * size.h).max(0) as usize)
    }
}

#[derive(Default)]
pub struct Pales {
    held: HashMap<PathBuf, Held>,
    /// Counts the times asked.
    turn: u64,
}

impl Pales {
    pub fn of(&self, path: &Path) -> Option<&(Picture, Size)> {
        self.held.get(path)?.made.as_ref()
    }

    /// The picture of a file is another one now.
    pub fn stale(&mut self, path: &Path) {
        if let Some(held) = self.held.get_mut(path) {
            held.of = None;
        }
    }

    /// Those of `files` that have to be asked for.
    fn want(&mut self, files: Vec<thumbs::Of>) -> Vec<thumbs::Of> {
        self.turn += 1;
        let mut waiting = Vec::new();
        for of in files {
            let new = Held { of: None, made: None, seen: 0 };
            let held = self.held.entry(of.0.clone()).or_insert(new);
            held.seen = self.turn;
            if held.of.as_ref() != Some(&of) {
                held.of = Some(of.clone());
                waiting.push(of);
            }
        }
        trim(&mut self.held, self.turn, &KEPT, |held| (held.seen, held.bytes()));
        waiting
    }
}

/// Paler pictures, on their way to the terminal.
pub type Made = Vec<(thumbs::Of, Size, Still)>;

/// The small picture of a file, paler. Without a `ground` what is under it shows through.
fn paler(of: &thumbs::Of, thumbs: &Thumbs, ground: Option<Color>) -> Option<(Size, Still)> {
    let mut edges = [of.2, Edge::Normal].into_iter();
    let thumb = edges.find_map(|edge| thumbs.cached(&of.0, edge))?;
    let Still::Pixels { size, format, bytes } = thumb.still().decoded()? else { return None };
    let mut image = Image { w: size.w as usize, h: size.h as usize, rgba: bytes.to_vec() };
    if !format.alpha() {
        image.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel[3] = 255);
    }
    image.fade(PALE, ground.map(rgb));
    Some((size, Still::pixels(size, Format::Rgba, image.rgba)))
}

impl Files {
    /// Whether what lies at `path` is cut or being dragged.
    pub(super) fn is_pale(&self, path: &Path) -> bool {
        self.is_cut(path) || self.taken.holds(path)
    }

    /// Has paler pictures made of those of `files`, which are in view, that are to be pale.
    pub(super) fn want_pale(&mut self, ui: &mut Ui<Self>, files: Vec<thumbs::Of>) {
        if files.is_empty() && self.pales.held.is_empty() {
            return;
        }
        if !self.taken.is_carrying() && !self.cut {
            return self.pales.held.clear();
        }
        let waiting = self.pales.want(files);
        // half blocks have no way to let through what is under them
        let sharp = ui.pictures_can().colors == Colors::Full;
        let ground = (!sharp).then(|| solid(ui.theme()));
        for some in waiting.chunks(waiting.len().div_ceil(JOBS).max(1)) {
            let (some, thumbs) = (some.to_vec(), self.thumbs.clone());
            ui.spawn(move |cancel: &Cancel| {
                let wanted = some.into_iter().take_while(|_| !cancel.is_cancelled());
                let made = wanted.filter_map(|of| {
                    let (size, still) = paler(&of, &thumbs, ground)?;
                    Some((of, size, still))
                });
                Msg::Paled(made.collect())
            });
        }
    }

    pub(super) fn paled(&mut self, ui: &mut Ui<Self>, made: Made) {
        for (of, size, still) in made {
            let tile = self.tile_of(&of.0);
            let cells = tile
                .map_or(Size::new(0, 0), |tile| views::file_covers(size, tile, ui.cell_pixels()));
            ui.picture_then(still, cells, move |picture| Msg::Pale(of, picture, size));
        }
    }

    /// The paler picture of a file is there.
    pub(super) fn pale_came(&mut self, of: &thumbs::Of, picture: Picture, size: Size) {
        if let Some(held) = self.pales.held.get_mut(&of.0) {
            held.made = Some((picture, size));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paler_picture_is_asked_for_once_and_again_for_another() {
        let mut pales = Pales::default();
        let of = |name: &str, time| (PathBuf::from(name), time, Edge::Normal);
        let both = || vec![of("/a", 1), of("/b", 1)];
        assert_eq!(pales.want(both()), both());
        assert_eq!(pales.want(both()), []);
        // written anew
        assert_eq!(pales.want(vec![of("/a", 2), of("/b", 1)]), [of("/a", 2)]);
        // its picture came anew, in another size or in place of one that wasn't whole
        pales.stale(Path::new("/b"));
        assert_eq!(pales.want(vec![of("/a", 2), of("/b", 1)]), [of("/b", 1)]);
    }
}
