//! The last count of a folder, kept so that the next opening can show it at once. Only what
//! the view can draw is in it: the large folders whole, the small things summed.

use std::collections::BinaryHeap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::arcs::{Cut, LEVELS, Piece, deepen};

/// The first bytes; a file of another kind or version is not read.
const MAGIC: &[u8] = b"files-usage 1\n";
/// The most pieces in one count, about a megabyte of them.
pub(super) const NODES: usize = 20_000;
/// The most counts kept, the one written longest ago going first.
const COUNTS: usize = 16;
/// A file larger than this is none of ours.
const BYTES: u64 = 8 << 20;
/// What a piece can say of its size.
pub(super) const NOTES: [&str; 3] =
    ["could not be read", "another drive, not counted", "some of it could not be read"];

/// A piece as it is kept. Its name is the one on the disk, so that it leads back there.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Node {
    pub name: OsString,
    pub size: u64,
    pub files: u64,
    pub folders: u64,
    /// How many small things this one is; 0 for a piece of its own.
    pub smaller: u32,
    pub folder: bool,
    /// 0 for none, else one more than its place in [`NOTES`].
    pub note: u8,
    /// The largest first, the summed ones last.
    pub below: Vec<Node>,
}

/// A count as it was when it was done.
#[derive(Debug, PartialEq)]
pub struct Saved {
    pub at: SystemTime,
    root: PathBuf,
    tree: Node,
}

impl Saved {
    pub(super) fn new(root: PathBuf, tree: Node) -> Self {
        Self { at: SystemTime::now(), root, tree }
    }

    fn node(&self, keys: &[u64]) -> Option<&Node> {
        keys.iter().try_fold(&self.tree, |node, &key| node.below.get(usize::try_from(key).ok()?))
    }

    /// The folder `keys` lead to from the root, cut as `cut` wants it.
    pub fn piece(&self, keys: &[u64], cut: Cut) -> Option<Piece> {
        let node = self.node(keys)?;
        let mut piece = match cut {
            Cut::Rings => build(node, LEVELS, node.size / 180),
            Cut::Web { depth, most } => web(node, (depth, most)),
        };
        piece.key = keys.last().copied().unwrap_or(0);
        // worded as the list words what it folds away, so that nothing changes when the new
        // count takes over
        if let Some(rest) = piece.below.last_mut().filter(|p| p.smaller > 0) {
            rest.name = format!("{} more", rest.smaller);
        }
        // one past the limit has its size and nothing in it
        if piece.below.is_empty() && piece.size > 0 {
            piece.note = piece.note.or(Some("counting"));
        }
        Some(piece)
    }

    /// The way the view takes from the root to the folder at `path`, if it is kept.
    pub fn way(&self, path: &Path) -> Option<Vec<(u64, String)>> {
        let mut node = &self.tree;
        let parts = path.strip_prefix(&self.root).ok()?.components();
        parts
            .map(|part| {
                let name = part.as_os_str();
                let key = node.below.iter().position(|n| n.smaller == 0 && n.name == name)?;
                node = &node.below[key];
                node.folder.then(|| (key as u64, name.to_string_lossy().into_owned()))
            })
            .collect()
    }

    /// Where the piece of the last of `keys` was.
    pub fn path(&self, keys: &[u64]) -> Option<PathBuf> {
        let mut node = &self.tree;
        let mut path = self.root.clone();
        for &key in keys {
            node = node.below.get(usize::try_from(key).ok()?).filter(|n| n.smaller == 0)?;
            path.push(&node.name);
        }
        Some(path)
    }

    /// Writes it under `cache`, readable by the user alone, and lets the oldest go.
    pub fn write(&self, cache: &Path) -> io::Result<()> {
        let folder = folder(cache);
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
        let mut bytes = MAGIC.to_vec();
        let at = self.at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        bytes.extend(at.to_le_bytes());
        put_name(&mut bytes, self.root.as_os_str());
        put(&mut bytes, &self.tree);
        let path = file(cache, &self.root);
        let part = path.with_extension(format!("{}.part", std::process::id()));
        let _ = fs::remove_file(&part);
        let mut new =
            fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&part)?;
        new.write_all(&bytes).and_then(|()| fs::rename(&part, &path))?;
        forget_old(&folder)
    }

    /// The count kept of `root`. None where there is none, or the file is not one to trust.
    pub fn read(cache: &Path, root: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        let found = fs::File::open(file(cache, root)).ok()?;
        found.take(BYTES).read_to_end(&mut bytes).ok()?;
        let mut rest = bytes.strip_prefix(MAGIC)?;
        let at = UNIX_EPOCH.checked_add(Duration::from_secs(number(&mut rest)?))?;
        if take_name(&mut rest)? != root.as_os_str() {
            return None;
        }
        let mut left = NODES * 2;
        let tree = take(&mut rest, &mut left, 0)?;
        rest.is_empty().then(|| Self { at, root: root.to_owned(), tree })
    }
}

/// What is below `node` as the graph takes it.
fn web(node: &Node, limit: (u32, usize)) -> Piece {
    // nodes by the way to them, so that the heap can order them
    let mut found = vec![node];
    deepen(build(node, 0, 0), 0usize, usize::MAX, limit, |n, cap| {
        let mut rest = Piece::default();
        let mut below = Vec::new();
        for (key, node) in found[n].below.iter().enumerate() {
            if node.smaller > 0 || below.len() >= cap {
                rest.smaller = rest.smaller.saturating_add(node.smaller.max(1));
                rest.size = rest.size.saturating_add(node.size);
                rest.files = rest.files.saturating_add(node.files);
                continue;
            }
            let mut piece = build(node, 0, 0);
            piece.key = key as u64;
            let inside = (!node.below.is_empty()).then(|| {
                found.push(node);
                found.len() - 1
            });
            below.push((piece, inside));
        }
        (below, rest)
    })
}

fn build(node: &Node, depth: u32, least: u64) -> Piece {
    let mut piece = Piece {
        name: node.name.to_string_lossy().into_owned(),
        size: node.size,
        files: node.files,
        folders: node.folders,
        folder: node.folder,
        smaller: node.smaller,
        note: usize::from(node.note).checked_sub(1).and_then(|n| NOTES.get(n).copied()),
        ..Piece::default()
    };
    if depth == 0 {
        return piece;
    }
    let mut rest = Piece::default();
    for (key, below) in node.below.iter().enumerate() {
        // as the live count does: further out only what a ring can show
        if below.smaller > 0 || (depth < LEVELS && below.size <= least) {
            rest.smaller = rest.smaller.saturating_add(below.smaller.max(1));
            rest.size = rest.size.saturating_add(below.size);
            rest.files = rest.files.saturating_add(below.files);
            continue;
        }
        let mut child = build(below, depth - 1, least);
        child.key = key as u64;
        piece.below.push(child);
    }
    if rest.smaller > 0 {
        rest.name = format!("{} smaller", rest.smaller);
        rest.key = u64::MAX;
        piece.below.push(rest);
    }
    piece
}

/// Largest first: `of` gives a folder's children, and which of them are folders to look into,
/// each with what it is asked for by. Stops at [`NODES`], leaving the rest as sums.
pub(super) fn grow<T: Copy + Ord>(
    tree: Node,
    first: T,
    mut of: impl FnMut(T) -> Vec<(Node, Option<T>)>,
) -> Node {
    // flat while it grows: each node with where its children are
    let mut nodes = vec![(tree, Vec::new())];
    let mut open = BinaryHeap::from([(nodes[0].0.size, first, 0)]);
    while let Some((size, what, at)) = open.pop() {
        if nodes.len() >= NODES {
            break;
        }
        let mut below = of(what);
        below.sort_by(|a, b| b.0.size.cmp(&a.0.size).then_with(|| a.0.name.cmp(&b.0.name)));
        let mut rest = Node::default();
        // what the list folds away when its folder fills the middle, if that is more than one
        // (one without any size is, however small its folder)
        let tiny = |node: &Node| node.size < (size / 1000).max(1);
        let fold = below.iter().filter(|(node, _)| tiny(node)).count() > 1;
        for (node, inside) in below {
            if fold && tiny(&node) {
                rest.smaller = rest.smaller.saturating_add(1);
                rest.size += node.size;
                rest.files += node.files;
                continue;
            }
            let child = nodes.len();
            if let Some(inside) = inside {
                open.push((node.size, inside, child));
            }
            nodes.push((node, Vec::new()));
            nodes[at].1.push(child);
        }
        if rest.smaller > 0 {
            let summed = nodes.len();
            nodes[at].1.push(summed);
            nodes.push((rest, Vec::new()));
        }
    }
    // children lie after their folder, so from the back each is whole when it is taken
    for at in (0..nodes.len()).rev() {
        let below = std::mem::take(&mut nodes[at].1);
        let below = below.into_iter().map(|n| std::mem::take(&mut nodes[n].0)).collect();
        nodes[at].0.below = below;
    }
    nodes.swap_remove(0).0
}

fn folder(cache: &Path) -> PathBuf {
    cache.join("files/usage")
}

/// The file of `root`'s count. The name is inside too, so two that meet do no harm.
fn file(cache: &Path, root: &Path) -> PathBuf {
    let bytes = root.as_os_str().as_bytes();
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    folder(cache).join(format!("{hash:016x}"))
}

fn forget_old(folder: &Path) -> io::Result<()> {
    let mut found: Vec<(SystemTime, PathBuf)> = fs::read_dir(folder)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            Some((entry.metadata().ok()?.modified().ok()?, entry.path()))
        })
        .collect();
    found.sort();
    let over = found.len().saturating_sub(COUNTS);
    found.iter().take(over).try_for_each(|(_, path)| fs::remove_file(path))
}

fn put_name(bytes: &mut Vec<u8>, name: &OsStr) {
    bytes.extend((name.len() as u64).to_le_bytes());
    bytes.extend(name.as_bytes());
}

fn put(bytes: &mut Vec<u8>, node: &Node) {
    put_name(bytes, &node.name);
    let numbers = [
        node.size,
        node.files,
        node.folders,
        u64::from(node.smaller),
        u64::from(node.folder),
        u64::from(node.note),
        node.below.len() as u64,
    ];
    numbers.iter().for_each(|n| bytes.extend(n.to_le_bytes()));
    node.below.iter().for_each(|below| put(bytes, below));
}

fn number(rest: &mut &[u8]) -> Option<u64> {
    let (first, after) = rest.split_first_chunk()?;
    *rest = after;
    Some(u64::from_le_bytes(*first))
}

fn take_name(rest: &mut &[u8]) -> Option<OsString> {
    let length = usize::try_from(number(rest)?).ok()?;
    let (name, after) = rest.split_at_checked(length)?;
    *rest = after;
    Some(OsString::from_vec(name.to_vec()))
}

fn take(rest: &mut &[u8], left: &mut usize, depth: u32) -> Option<Node> {
    *left = left.checked_sub(1)?;
    let mut node = Node {
        name: take_name(rest)?,
        size: number(rest)?,
        files: number(rest)?,
        folders: number(rest)?,
        smaller: u32::try_from(number(rest)?).ok()?,
        folder: number(rest)? != 0,
        note: u8::try_from(number(rest)?).ok()?,
        below: Vec::new(),
    };
    let below = number(rest)?;
    // a name that would lead elsewhere than below its folder is not one a count found
    let leads_off = depth > 0
        && node.smaller == 0
        && (matches!(node.name.as_bytes(), b"" | b"." | b"..")
            || node.name.as_bytes().contains(&b'/'));
    if leads_off || depth > 2048 {
        return None;
    }
    for _ in 0..below {
        node.below.push(take(rest, left, depth + 1)?);
    }
    Some(node)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn node(name: &str, size: u64, below: Vec<Node>) -> Node {
        let folder = !below.is_empty();
        Node { name: name.into(), size, files: 1, folder, below, ..Node::default() }
    }

    fn place(name: &str) -> PathBuf {
        let program = std::env::current_exe().unwrap();
        let place = program.parent().unwrap().join(format!("saved-{name}"));
        let _ = fs::remove_dir_all(&place);
        place
    }

    #[test]
    fn what_is_written_is_read_back_and_a_broken_file_is_not() {
        let cache = place("round");
        let tree = node("r", 100, vec![node("a", 90, vec![node("b", 90, Vec::new())])]);
        let mut saved = Saved::new("/r".into(), tree);
        saved.at = UNIX_EPOCH + Duration::from_secs(1000);
        saved.write(&cache).unwrap();
        let path = file(&cache, Path::new("/r"));
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(Saved::read(&cache, Path::new("/r")), Some(saved));
        assert_eq!(Saved::read(&cache, Path::new("/other")), None);
        let whole = fs::read(&path).unwrap();
        for broken in [&whole[..whole.len() - 1], &[&whole[..], b"x"].concat(), b"files-usage 0\n"]
        {
            fs::write(&path, broken).unwrap();
            assert_eq!(Saved::read(&cache, Path::new("/r")), None);
        }
    }

    #[test]
    fn a_name_that_leads_elsewhere_is_not_read() {
        let cache = place("names");
        let tree = node("r", 100, vec![node("..", 90, Vec::new())]);
        Saved::new("/r".into(), tree).write(&cache).unwrap();
        assert_eq!(Saved::read(&cache, Path::new("/r")), None);
    }

    #[test]
    fn only_so_many_counts_are_kept() {
        let cache = place("many");
        for n in 0..COUNTS + 3 {
            let root = PathBuf::from(format!("/r{n}"));
            Saved::new(root, node("r", 1, Vec::new())).write(&cache).unwrap();
        }
        assert_eq!(fs::read_dir(folder(&cache)).unwrap().count(), COUNTS);
    }

    #[test]
    fn a_large_tree_is_cut_to_the_limit_and_small_things_are_summed() {
        // every folder has a hundred folders, without end
        let tree = grow(node("r", 1 << 60, Vec::new()), 1u64 << 60, |size| {
            let mut below: Vec<_> = (0..100)
                .map(|n| (node(&n.to_string(), size / 100, Vec::new()), Some(size / 100)))
                .collect();
            below.push((node("tiny", 0, Vec::new()), None));
            below.push((node("tinier", 0, Vec::new()), None));
            below
        });
        fn count(node: &Node) -> usize {
            1 + node.below.iter().map(count).sum::<usize>()
        }
        assert!((NODES..NODES + 103).contains(&count(&tree)));
        assert_eq!(tree.below.last().map(|n| n.smaller), Some(2));
    }
}
