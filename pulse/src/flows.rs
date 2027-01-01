//! What each program reads from the disks and writes to them, and what comes and goes by its
//! connections, so that the last minute of it is known before somebody asks, and the record knows
//! it as well.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use crate::links::{Carried, Links};
use crate::live;
use crate::read::Proc;
use crate::read::vitals::Flow;

/// Bytes since somebody began to look. Of others' processes only the system knows what they do with
/// disks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub disk: Option<Flow>,
    pub links: Flow,
}

#[derive(Default)]
pub struct Flows {
    links: Links,
    /// It looked before: what is new then began since.
    looked: bool,
    disk: HashMap<(i32, u64), Flow>,
    /// What each process has moved so far.
    sums: HashMap<(i32, u64), Moved>,
    carried: HashMap<u64, Flow>,
    /// Whose each connection is, if it is anybody's that may be known.
    owners: HashMap<u64, Option<i32>>,
}

fn since(was: Flow, now: Flow) -> Flow {
    Flow { into: now.into.saturating_sub(was.into), out: now.out.saturating_sub(was.out) }
}

fn add(to: &mut Flow, by: Flow) {
    to.into += by.into;
    to.out += by.out;
}

impl Flows {
    /// Writes down for each process what it has moved so far.
    pub fn look(&mut self, root: &Path, procs: &mut [Proc]) {
        let links = self.links.all();
        self.take(root, &links, procs);
    }

    fn take(&mut self, root: &Path, links: &[Carried], procs: &mut [Proc]) {
        for proc in procs.iter_mut() {
            proc.moved =
                Some(self.sums.get(&(proc.pid, proc.started)).copied().unwrap_or_default());
        }
        let mut disk = HashMap::with_capacity(self.disk.len());
        for proc in procs.iter_mut().filter(|proc| proc.mine) {
            let Some(now) = live::flow(&root.join(proc.pid.to_string())) else { continue };
            let id = (proc.pid, proc.started);
            let fresh = if self.looked { Flow::default() } else { now };
            let by = since(self.disk.get(&id).copied().unwrap_or(fresh), now);
            if let Some(moved) = &mut proc.moved {
                add(moved.disk.get_or_insert_default(), by);
            }
            disk.insert(id, now);
        }
        self.disk = disk;

        self.find(root, links, procs);
        let at: HashMap<i32, usize> =
            procs.iter().enumerate().map(|(nth, proc)| (proc.pid, nth)).collect();
        let mut carried = HashMap::with_capacity(links.len());
        for link in links {
            let fresh = if self.looked { Flow::default() } else { link.flow };
            let was = self.carried.get(&link.inode).copied().unwrap_or(fresh);
            carried.insert(link.inode, link.flow);
            let owner = self.owners.get(&link.inode).copied().flatten();
            let proc = owner.and_then(|pid| at.get(&pid)).map(|nth| &mut procs[*nth]);
            if let Some(moved) = proc.and_then(|proc| proc.moved.as_mut()) {
                add(&mut moved.links, since(was, link.flow));
            }
        }
        let sums = procs.iter().filter_map(|proc| Some(((proc.pid, proc.started), proc.moved?)));
        self.sums = sums.collect();
        (self.carried, self.looked) = (carried, true);
    }

    /// Finds out whose the new connections are. Who has some already is most likely to have them;
    /// one that is nobody's here is never looked for again.
    fn find(&mut self, root: &Path, links: &[Carried], procs: &[Proc]) {
        let there: HashSet<u64> = links.iter().map(|link| link.inode).collect();
        self.owners.retain(|inode, _| there.contains(inode));
        // one that was closed has no number any more
        let mut new: HashSet<u64> = there;
        new.retain(|inode| *inode != 0 && !self.owners.contains_key(inode));
        if new.is_empty() {
            return;
        }
        let known: HashSet<i32> = self.owners.values().flatten().copied().collect();
        let (likely, others): (Vec<i32>, Vec<i32>) = procs
            .iter()
            .filter(|proc| proc.mine)
            .map(|proc| proc.pid)
            .partition(|pid| known.contains(pid));
        for pid in likely.into_iter().chain(others) {
            let files = fs::read_dir(root.join(pid.to_string()).join("fd"));
            for file in files.into_iter().flatten().flatten() {
                let Ok(to) = fs::read_link(file.path()) else { continue };
                let inode = to.to_str().and_then(live::socket);
                if let Some(inode) = inode.filter(|inode| new.remove(inode)) {
                    self.owners.insert(inode, Some(pid));
                }
            }
            if new.is_empty() {
                return;
            }
        }
        self.owners.extend(new.into_iter().map(|inode| (inode, None)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::tests::Folder;

    #[test]
    fn what_each_one_has_moved_so_far() {
        let folder = Folder::new("flows-of-all");
        let proc = |pid: i32, mine: bool| Proc { pid, started: 1, mine, ..Proc::default() };
        let io = |pid: i32, into: u64| {
            folder.write(&format!("{pid}/io"), &format!("read_bytes: {into}\nwrite_bytes: 7\n"));
        };
        for (pid, inode) in [(10, 77), (11, 78)] {
            fs::create_dir_all(folder.0.join(format!("{pid}/fd"))).unwrap();
            let link = folder.0.join(format!("{pid}/fd/3"));
            std::os::unix::fs::symlink(format!("socket:[{inode}]"), link).unwrap();
            io(pid, 1000);
        }
        let link = |inode: u64, into: u64| Carried {
            inode,
            flow: Flow { into, out: 1 },
            peer: [1, 2, 3, 4].into(),
        };
        let mut flows = Flows::default();
        let mut look = |links: &[Carried], pids: &[(i32, bool)]| {
            let mut procs: Vec<Proc> = pids.iter().map(|(pid, mine)| proc(*pid, *mine)).collect();
            flows.take(&folder.0, links, &mut procs);
            let moved = procs.iter().filter_map(|proc| proc.moved);
            moved.map(|moved| (moved.disk, moved.links.into)).collect::<Vec<_>>()
        };
        let none = Some(Flow::default());
        let first = look(&[link(77, 500), link(99, 5)], &[(10, true), (12, false)]);
        assert_eq!(first, [(none, 0), (None, 0)], "what was before is not now");

        io(10, 1500);
        let all = [link(77, 800), link(78, 40), link(99, 900), link(0, 5)];
        let second = look(&all, &[(10, true), (11, true), (12, false)]);
        let disk = |into, out| Some(Flow { into, out });
        assert_eq!(second[0], (disk(500, 0), 300));
        assert_eq!(second[1], (disk(1000, 7), 40), "what is new began since");
        assert_eq!(second[2], (None, 0), "what is nobody's is told of nobody");

        // a connection that ended takes nothing back
        io(10, 1600);
        let third = look(&[link(78, 60)], &[(10, true), (11, true), (12, false)]);
        assert_eq!(third, [(disk(600, 0), 300), (disk(1000, 7), 60), (None, 0)]);
    }
}
