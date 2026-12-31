//! What stands in a folder, stored so that a copy for the window costs next to nothing.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Kind {
    /// Not looked at yet.
    #[default]
    Unknown,
    Folder,
    File,
    Pipe,
    Socket,
    Block,
    Char,
    /// A link that leads nowhere.
    Broken,
}

/// The same entry in every [`Shown`](super::Shown) of one [`Folder`](super::Folder), also after
/// it was renamed or changed place. Never given to another entry.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Id {
    pub(super) slot: u32,
    pub(super) life: u32,
}

/// What the disk says of an entry; of a link's target, where the link leads somewhere. Times are
/// nanoseconds since 1970.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Facts {
    pub size: u64,
    pub modified: i64,
    pub accessed: i64,
    /// None where the file system doesn't keep it.
    pub created: Option<i64>,
    /// The permission bits, with setuid, setgid and sticky.
    pub mode: u16,
    pub uid: u32,
    pub gid: u32,
    /// How many names the file has.
    pub links: u32,
    pub inode: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub id: Id,
    pub name: &'a OsStr,
    /// What it is, or for a link what it leads to.
    pub kind: Kind,
    pub link: bool,
    /// None until it has been looked at, and where that isn't allowed.
    pub facts: Option<&'a Facts>,
}

impl Entry<'_> {
    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }

    pub fn is_hidden(&self) -> bool {
        self.name.as_bytes().first() == Some(&b'.')
    }

    /// What follows the last dot, empty for `.bashrc`, `Makefile` and folders.
    pub fn extension(&self) -> &[u8] {
        if self.is_folder() { b"" } else { extension(self.name.as_bytes()) }
    }
}

pub(super) fn extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b'.') {
        Some(at) if at > 0 => &name[at + 1..],
        _ => b"",
    }
}

pub(super) const PART: usize = 1024;
/// Names a part holds before the ones no longer in use are thrown out.
const PART_NAMES: usize = 1 << 20;

#[derive(Clone, Copy, Default)]
struct Row {
    at: u32,
    len: u32,
    life: u32,
    kind: Kind,
    link: bool,
    live: bool,
    known: bool,
    facts: Facts,
}

#[derive(Clone, Default)]
struct Part {
    names: Vec<u8>,
    rows: Vec<Row>,
}

impl Part {
    fn name(&self, row: &Row) -> &[u8] {
        &self.names[row.at as usize..(row.at + row.len) as usize]
    }

    fn set_name(&mut self, row: usize, name: &[u8]) {
        if self.names.len() > PART_NAMES {
            let old = std::mem::take(&mut self.names);
            for row in &mut self.rows {
                let from = row.at as usize;
                row.at = self.names.len() as u32;
                self.names.extend_from_slice(&old[from..from + row.len as usize]);
            }
        }
        self.rows[row].at = self.names.len() as u32;
        self.rows[row].len = name.len() as u32;
        self.names.extend_from_slice(name);
    }
}

/// From this slot on they are entries of other folders.
pub(super) const GRAFTED: u32 = 1 << 31;

/// The entries by slot. A clone shares the parts, and a change copies only the part it is in.
#[derive(Clone, Default)]
pub(super) struct Entries {
    parts: Vec<Arc<Part>>,
    /// Parts of other folders, only ever looked at.
    grafts: Vec<Arc<Part>>,
    len: u32,
    free: Vec<u32>,
}

impl Entries {
    /// Slots, those without an entry included.
    pub fn slots(&self) -> u32 {
        self.len
    }

    pub fn parts(&self) -> usize {
        self.parts.len()
    }

    /// Makes room for `parts` of other folders.
    pub fn grow(&mut self, parts: u32) {
        self.grafts.resize(parts as usize, Arc::default());
    }

    /// Takes in the part `own` of `other`, as number `at`.
    pub fn graft(&mut self, at: u32, other: &Entries, own: usize) {
        self.grafts[at as usize] = other.parts[own].clone();
    }

    /// The part that holds `slot`, among those of its kind.
    fn place(&self, slot: u32) -> (&[Arc<Part>], usize) {
        match slot.checked_sub(GRAFTED) {
            Some(slot) => (&self.grafts, slot as usize / PART),
            None => (&self.parts, slot as usize / PART),
        }
    }

    fn row(&self, slot: u32) -> (&Part, &Row) {
        let (parts, at) = self.place(slot);
        let part = &*parts[at];
        (part, &part.rows[slot as usize % PART])
    }

    fn part_mut(&mut self, slot: u32) -> (&mut Part, usize) {
        (Arc::make_mut(&mut self.parts[slot as usize / PART]), slot as usize % PART)
    }

    pub fn add(&mut self, name: &[u8], kind: Kind, link: bool) -> u32 {
        let slot = self.free.pop().unwrap_or_else(|| {
            if (self.len as usize).is_multiple_of(PART) {
                self.parts.push(Arc::default());
            }
            self.len += 1;
            let slot = self.len - 1;
            self.part_mut(slot).0.rows.push(Row::default());
            slot
        });
        let (part, row) = self.part_mut(slot);
        part.set_name(row, name);
        let (at, len, life) = (part.rows[row].at, part.rows[row].len, part.rows[row].life + 1);
        part.rows[row] = Row { at, len, life, kind, link, live: true, ..Row::default() };
        slot
    }

    pub fn remove(&mut self, slot: u32) {
        let (part, row) = self.part_mut(slot);
        part.rows[row].live = false;
        self.free.push(slot);
    }

    pub fn rename(&mut self, slot: u32, name: &[u8]) {
        let (part, row) = self.part_mut(slot);
        part.set_name(row, name);
    }

    pub fn learn(&mut self, slot: u32, kind: Kind, link: bool, facts: Option<Facts>) {
        let (part, row) = self.part_mut(slot);
        let row = &mut part.rows[row];
        (row.kind, row.link) = (kind, link);
        row.known = facts.is_some();
        row.facts = facts.unwrap_or_default();
    }

    pub fn is_live(&self, slot: u32) -> bool {
        self.row(slot).1.live
    }

    pub fn name(&self, slot: u32) -> &[u8] {
        let (part, row) = self.row(slot);
        part.name(row)
    }

    pub fn id(&self, slot: u32) -> Id {
        Id { slot, life: self.row(slot).1.life }
    }

    /// The slot of `id`, if that entry is still there.
    pub fn slot(&self, id: Id) -> Option<u32> {
        let (parts, at) = self.place(id.slot);
        let row = parts.get(at)?.rows.get(id.slot as usize % PART)?;
        (row.live && row.life == id.life).then_some(id.slot)
    }

    pub fn get(&self, slot: u32) -> Entry<'_> {
        let (part, row) = self.row(slot);
        Entry {
            id: Id { slot, life: row.life },
            name: OsStr::from_bytes(part.name(row)),
            kind: row.kind,
            link: row.link,
            facts: row.known.then_some(&row.facts),
        }
    }

    pub fn live(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.len).filter(|&slot| self.is_live(slot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_used_again_is_another_entry() {
        let mut entries = Entries::default();
        let a = entries.add(b"a", Kind::File, false);
        let was = entries.id(a);
        entries.remove(a);
        assert_eq!(entries.slot(was), None);
        let b = entries.add(b"b", Kind::File, false);
        assert_eq!(a, b);
        assert_eq!(entries.slot(was), None);
        assert_eq!(entries.slot(entries.id(b)), Some(b));
        assert!(entries.get(b).facts.is_none());
    }

    #[test]
    fn a_clone_keeps_what_it_was_made_with() {
        let mut entries = Entries::default();
        for n in 0..3000 {
            entries.add(format!("file {n}").as_bytes(), Kind::File, false);
        }
        let before = entries.clone();
        entries.rename(2000, b"other");
        entries.learn(5, Kind::Folder, false, Some(Facts { size: 7, ..Facts::default() }));
        assert_eq!(before.name(2000), b"file 2000");
        assert_eq!(entries.name(2000), b"other");
        assert_eq!(before.get(5).kind, Kind::File);
        assert_eq!(entries.get(5).facts.unwrap().size, 7);
        assert!(Arc::ptr_eq(&before.parts[1], &entries.parts[1]) == (2000 / PART != 1));
        assert!(Arc::ptr_eq(&before.parts[2], &entries.parts[2]));
    }

    #[test]
    fn names_thrown_out_leave_the_others_whole() {
        let mut entries = Entries::default();
        let (kept, changing) =
            (entries.add(b"kept", Kind::File, false), entries.add(b"x", Kind::File, false));
        let long = [b'n'; 200];
        for _ in 0..3 * PART_NAMES / long.len() {
            entries.rename(changing, &long);
        }
        assert_eq!(entries.name(kept), b"kept");
        assert_eq!(entries.name(changing), long);
        assert!(entries.parts[0].names.len() <= PART_NAMES + long.len());
    }

    #[test]
    fn extensions() {
        for (name, ext) in
            [("a.txt", "txt"), (".bashrc", ""), ("a.tar.gz", "gz"), ("Makefile", ""), ("a.", "")]
        {
            assert_eq!(extension(name.as_bytes()), ext.as_bytes(), "{name}");
        }
    }
}
