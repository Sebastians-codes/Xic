//! Where the pieces of a tree lie around the middle.

use std::collections::BinaryHeap;

/// The rings drawn around the middle.
pub const LEVELS: u32 = 4;

/// A narrower piece is counted among the smaller ones: 2 degrees.
const NARROW: f64 = 1.0 / 180.0;

/// A part of the whole, and what it is made of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    pub name: String,
    pub size: u64,
    pub files: u64,
    /// The largest first.
    pub below: Vec<Piece>,
    /// Whatever its maker knows it by; the view hands it back and never reads it.
    pub key: u64,
    /// How many small pieces this one is, gathered by its maker; 0 for a piece of its own.
    pub smaller: u32,
    /// It can be gone into, whether or not pieces of it are here.
    pub folder: bool,
    /// How many folders lie in it, at any depth.
    pub folders: u64,
    /// Why its size may not be all of it.
    pub note: Option<&'static str>,
}

impl Piece {
    pub fn file(name: impl Into<String>, size: u64) -> Self {
        let name = name.into();
        Self { name, size, files: 1, ..Self::default() }
    }

    /// Holds `below`, and is as large as all of it.
    pub fn folder(name: impl Into<String>, mut below: Vec<Piece>) -> Self {
        // the gathered ones stay last, however much they are together
        below.sort_by(|a, b| {
            let gathered = (a.smaller > 0).cmp(&(b.smaller > 0));
            gathered.then(b.size.cmp(&a.size)).then_with(|| a.name.cmp(&b.name))
        });
        let size = below.iter().map(|p| p.size).sum();
        let files = below.iter().map(|p| p.files).sum();
        let folders = below.iter().map(|p| p.folders + u64::from(p.folder)).sum();
        Self { name: name.into(), size, files, folders, below, folder: true, ..Self::default() }
    }

    /// The piece that `path` leads to, one index into [`below`](Self::below) a step.
    pub fn get(&self, path: &[u32]) -> Option<&Piece> {
        path.iter().try_fold(self, |piece, &at| piece.below.get(at as usize))
    }
}

/// What a source is asked to cut out of the folder in the middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// As deep as the rings go, and no smaller than they can show.
    Rings,
    /// The graph's: every file and folder down to `depth` levels, 0 for all there are. Past
    /// `most` pieces no more folders are opened, which is enough to tell that there are too
    /// many to be cut here.
    Web { depth: u32, most: usize },
}

/// Grows `root` downwards, the largest folders first, for the graph, to `depth` levels (0: all)
/// or a little over `most` pieces: the middle
/// lists all of its own up to `middle`. `of` answers what lies in a folder, the largest
/// `cap` of them by themselves, each folder with what it is asked for by, and the rest as one.
pub(super) fn deepen<T: Copy + Ord>(
    root: Piece,
    first: T,
    middle: usize,
    (depth, most): (u32, usize),
    mut of: impl FnMut(T, usize) -> (Vec<(Piece, Option<T>)>, Piece),
) -> Piece {
    // flat while it grows: each piece with where its pieces are
    let mut pieces = vec![(root, Vec::new(), 0)];
    let mut open = BinaryHeap::from([(pieces[0].0.size, first, 0)]);
    while let Some((_, what, at)) = open.pop() {
        if pieces.len() > most {
            break;
        }
        let level = pieces[at].2 + 1;
        let (mut below, mut rest) = of(what, if at == 0 { middle } else { usize::MAX });
        below.sort_by(|a, b| b.0.size.cmp(&a.0.size).then_with(|| a.0.name.cmp(&b.0.name)));
        if rest.smaller > 0 {
            rest.name = format!("{} smaller", rest.smaller);
            rest.key = u64::MAX;
            below.push((rest, None));
        }
        for (piece, inside) in below {
            let child = pieces.len();
            if let Some(inside) = inside
                && (depth == 0 || level < depth)
            {
                open.push((piece.size, inside, child));
            }
            pieces.push((piece, Vec::new(), level));
            pieces[at].1.push(child);
        }
    }
    // pieces lie after their folder, so from the back each is whole when it is taken
    for at in (0..pieces.len()).rev() {
        let below = std::mem::take(&mut pieces[at].1);
        let below = below.into_iter().map(|n| std::mem::take(&mut pieces[n].0)).collect();
        pieces[at].0.below = below;
    }
    pieces.swap_remove(0).0
}

/// The step no piece has: where the smaller ones lie together.
pub const GATHERED: u32 = u32::MAX;
/// The step of the list's "n more" row, which is no piece either.
pub const MORE: u32 = u32::MAX - 1;

/// A piece's stretch of its ring.
#[derive(Clone, Debug, PartialEq)]
pub struct Arc {
    /// Where it begins and ends, in turns clockwise from the top.
    pub from: f64,
    pub to: f64,
    /// Its ring, the innermost is 0.
    pub ring: u32,
    /// The way to it from the middle; that of the smaller ones together ends in [`GATHERED`].
    pub path: Vec<u32>,
    /// How many pieces it stands for when it is "n smaller", else 0.
    pub smaller: u32,
    pub size: u64,
    pub files: u64,
}

/// The arcs around `middle`, ring by ring and clockwise within each.
pub fn lay(middle: &Piece) -> Vec<Arc> {
    let mut arcs = Vec::new();
    spread(middle, (0.0, 1.0), &mut Vec::new(), &mut arcs);
    arcs.sort_by(|a, b| a.ring.cmp(&b.ring).then(a.from.total_cmp(&b.from)));
    arcs
}

fn spread(piece: &Piece, (from, to): (f64, f64), path: &mut Vec<u32>, arcs: &mut Vec<Arc>) {
    let ring = path.len() as u32;
    if ring >= LEVELS || piece.size == 0 {
        return;
    }
    let turns = (to - from) / piece.size as f64;
    let mut at = from;
    // those too narrow to be seen lie together after the rest, wherever their maker put them
    let (mut size, mut files, mut smaller) = (0, 0, 0);
    for (n, below) in piece.below.iter().enumerate() {
        let wide = below.size as f64 * turns;
        if wide < NARROW || below.smaller > 0 {
            size += below.size;
            files += below.files;
            smaller += below.smaller.max(1);
            continue;
        }
        path.push(n as u32);
        arcs.push(Arc {
            from: at,
            to: at + wide,
            ring,
            path: path.clone(),
            smaller: 0,
            size: below.size,
            files: below.files,
        });
        spread(below, (at, at + wide), path, arcs);
        path.pop();
        at += wide;
    }
    if size as f64 * turns >= NARROW / 4.0 {
        let mut path = path.clone();
        path.push(GATHERED);
        let to = at + size as f64 * turns;
        arcs.push(Arc { from: at, to, ring, path, smaller, size, files });
    }
}

/// The arc at `turn` in `ring`, as [`lay`] ordered them.
pub fn under(arcs: &[Arc], ring: u32, turn: f64) -> Option<usize> {
    let after = arcs.partition_point(|a| (a.ring, a.from) <= (ring, turn));
    let at = after.checked_sub(1)?;
    (arcs[at].ring == ring && turn < arcs[at].to).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Piece {
        let mut many: Vec<Piece> = (0..100).map(|n| Piece::file(format!("{n}"), 1)).collect();
        many.push(Piece::folder("big", vec![Piece::file("a", 600), Piece::file("b", 300)]));
        Piece::folder("root", many)
    }

    #[test]
    fn arcs_fill_their_parent_and_the_narrow_ones_are_one() {
        let arcs = lay(&tree());
        let first: Vec<_> = arcs.iter().filter(|a| a.ring == 0).collect();
        assert_eq!(first.len(), 2);
        assert_eq!((first[0].size, first[0].path.as_slice()), (900, &[0][..]));
        assert_eq!((first[1].smaller, first[1].files, first[1].size), (100, 100, 100));
        assert!((first[1].to - 1.0).abs() < 1e-9);
        let second: Vec<_> = arcs.iter().filter(|a| a.ring == 1).collect();
        assert_eq!(second.iter().map(|a| a.size).collect::<Vec<_>>(), [600, 300]);
        assert!((second[1].to - 0.9).abs() < 1e-9);
    }

    #[test]
    fn a_turn_finds_the_arc_it_is_in() {
        let arcs = lay(&tree());
        assert_eq!(under(&arcs, 0, 0.5), Some(0));
        assert_eq!(under(&arcs, 0, 0.95), Some(1));
        assert_eq!(under(&arcs, 1, 0.95), None, "nothing lies beyond the smaller ones");
        assert_eq!(under(&arcs, 2, 0.1), None);
    }
}
