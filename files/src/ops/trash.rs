//! The freedesktop trash, and deleting for good.

use std::collections::BTreeSet;
use std::ffi::{CStr, OsStr, OsString};
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::fs::{AtFlags, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;

use super::copy::{holds, is_folder, mounted, parent_of, plain_name, rename_new};
use super::job::Job;
use super::{Dirs, Step};

/// An item in a trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trashed {
    /// Where it is now.
    pub file: PathBuf,
    /// Its `.trashinfo`.
    pub info: PathBuf,
    /// Where it was.
    pub original: PathBuf,
    /// Local time, `2026-12-30T12:34:56`.
    pub deleted: String,
}

pub(super) fn user_dirs() -> Dirs {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    Dirs { data, mounts: mounts_of(&fs::read("/proc/self/mounts").unwrap_or_default()) }
}

/// File systems that are the kernel's or a helper's own face, never a drive with a trash. Looking
/// into an automount would mount it.
const NO_DRIVES: [&str; 22] = [
    "autofs",
    "binfmt_misc",
    "bpf",
    "cgroup",
    "cgroup2",
    "configfs",
    "debugfs",
    "devpts",
    "devtmpfs",
    "efivarfs",
    "fuse.gvfsd-fuse",
    "fuse.portal",
    "fusectl",
    "hugetlbfs",
    "mqueue",
    "nsfs",
    "proc",
    "pstore",
    "securityfs",
    "squashfs",
    "sysfs",
    "tracefs",
];

/// The places in `/proc/self/mounts` where a trash can be.
fn mounts_of(table: &[u8]) -> Vec<PathBuf> {
    table
        .split(|&b| b == b'\n')
        .filter_map(|line| {
            let mut fields = line.split(|&b| b == b' ');
            let (_, place, kind) = (fields.next()?, fields.next()?, fields.next()?);
            let place = PathBuf::from(OsString::from_vec(unescape_mount(place)));
            let kernels = ["/proc", "/sys", "/dev"].iter().any(|top| place.starts_with(top));
            let drive = !kernels && !NO_DRIVES.iter().any(|no| no.as_bytes() == kind);
            drive.then_some(place)
        })
        .collect()
}

/// `\040` and the like, as `/proc/self/mounts` writes a space.
fn unescape_mount(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, mut tail)) = rest.split_first() {
        let octal = tail.get(..3).filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)));
        match octal {
            Some(d) if first == b'\\' => {
                out.push((d[0] - b'0') << 6 | (d[1] - b'0') << 3 | (d[2] - b'0'));
                tail = &tail[3..];
            }
            _ => out.push(first),
        }
        rest = tail;
    }
    out
}

/// How long the trashes may all be silent before those still being read are left out.
const PATIENCE: Duration = Duration::from_millis(1500);

/// What the trashes hold, newest first. A drive that doesn't answer is left out, after a wait.
pub fn trash_list(dirs: &Dirs) -> Vec<Trashed> {
    let data = dirs.data.clone();
    // the home trash has no drive's top
    let tops = std::iter::once(PathBuf::new()).chain(dirs.mounts.iter().cloned()).collect();
    let mut items = gather(tops, PATIENCE, move |top, found| {
        if top.as_os_str().is_empty() {
            return read_trash(&data.join("Trash"), top, &data, found);
        }
        let uid = rustix::process::getuid().as_raw();
        read_trash(&top.join(".Trash").join(uid.to_string()), top, top, found);
        read_trash(&top.join(format!(".Trash-{uid}")), top, top, found);
    });
    items.sort_by(|a, b| b.deleted.cmp(&a.deleted).then_with(|| a.file.cmp(&b.file)));
    items
}

/// Reads each of `places` on a thread of its own, so that one that hangs holds up no other. A
/// thread that stays silent is left behind, and its place passed by until it has come back.
fn gather<T: Send + 'static>(
    places: Vec<PathBuf>,
    patience: Duration,
    read: impl Fn(&Path, &mut dyn FnMut(T)) + Send + Sync + 'static,
) -> Vec<T> {
    static STUCK: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    let stuck = || STUCK.lock().unwrap_or_else(PoisonError::into_inner);
    let read = Arc::new(read);
    let (send, receive) = mpsc::channel();
    let mut waited = BTreeSet::new();
    for place in places {
        if stuck().contains(&place) || !waited.insert(place.clone()) {
            continue;
        }
        let (read, send) = (read.clone(), send.clone());
        std::thread::spawn(move || {
            read(&place, &mut |item| drop(send.send((Some(item), place.clone()))));
            // cleared first: whoever gives up after this finds the place in the channel
            STUCK.lock().unwrap_or_else(PoisonError::into_inner).remove(&place);
            let _ = send.send((None, place));
        });
    }
    let mut items = Vec::new();
    while !waited.is_empty() {
        let Ok((item, place)) = receive.recv_timeout(patience) else {
            stuck().append(&mut waited);
            break;
        };
        match item {
            Some(item) => items.push(item),
            None => drop(waited.remove(&place)),
        }
    }
    items
}

/// The items of one trash. `top` is empty for the home trash, `under` is where an item with a path
/// that can't be trusted is said to be from.
fn read_trash(trash: &Path, top: &Path, under: &Path, found: &mut dyn FnMut(Trashed)) {
    for entry in fs::read_dir(trash.join("info")).into_iter().flatten().flatten() {
        let info = entry.path();
        let name = entry.file_name();
        let Some(stem) = name.as_bytes().strip_suffix(b".trashinfo") else { continue };
        let file = trash.join("files").join(OsStr::from_bytes(stem));
        // a drive can hold anything: reading a pipe would never end
        if !entry.file_type().is_ok_and(|kind| kind.is_file())
            || fs::symlink_metadata(&file).is_err()
        {
            continue;
        }
        let Ok(text) = fs::read(&info) else { continue };
        let field =
            |key: &[u8]| text.split(|&b| b == b'\n').find_map(|line| line.strip_prefix(key));
        let Some(path) = field(b"Path=") else { continue };
        let path = PathBuf::from(OsString::from_vec(decode(path)));
        // a drive's trash names places on that drive, and no trash climbs out with `..`
        let inside = !path.components().any(|c| c == Component::ParentDir)
            && path.is_absolute() == top.as_os_str().is_empty();
        let original = if inside { top.join(path) } else { under.join(OsStr::from_bytes(stem)) };
        let deleted = field(b"DeletionDate=").unwrap_or_default();
        let deleted = String::from_utf8_lossy(deleted).into_owned();
        found(Trashed { file, info, original, deleted });
    }
}

impl Job<'_> {
    pub(super) fn trash_all(&mut self, paths: &[PathBuf]) {
        self.record.label("trash", paths.len());
        self.progress.items_total += paths.len() as u64;
        for path in paths {
            if !self.control.go() {
                break;
            }
            self.at(path);
            self.attempt(path, |job| job.trash_one(path));
            self.progress.items_done += 1;
        }
    }

    /// Puts `path` into the trash of its drive and records it.
    pub(super) fn trash_one(&mut self, path: &Path) -> io::Result<()> {
        let name = plain_name(path).ok_or_else(|| io::Error::other("this can't be trashed"))?;
        let device = fs::symlink_metadata(path)?.dev();
        let home = self.dirs.data.join("Trash");
        let parent = parent_of(path);
        let (mut trash, mut top) = (home.clone(), None);
        if device_of(&self.dirs.data)? != fs::metadata(parent)?.dev() {
            // only on drives that are listed, so that what goes in is seen again
            let real = fs::canonicalize(parent)?;
            let mount = self.dirs.mounts.iter().filter(|top| real.starts_with(top));
            if let Some(mount) = mount.max_by_key(|top| top.as_os_str().len())
                && let Some(own) = drive_trash(mount)
            {
                (trash, top) = (own, Some(mount.clone()));
            }
        }
        if holds(path, &trash) || holds(&trash.join("files"), path) {
            return Err(io::Error::other("the trash can't go into the trash"));
        }
        if device != fs::metadata(parent)?.dev() || mounted(path) {
            return Err(io::Error::other("a mounted drive can't be trashed"));
        }
        let original = match &top {
            // on another drive the path is kept from the drive's top, wherever it is mounted
            Some(top) => path.strip_prefix(top).unwrap_or(path),
            None => path,
        };
        let deleted = local_time(SystemTime::now());
        let (file, info) = claim(&trash, name, original, &deleted)?;
        let moved = rename_new(path, &file).or_else(|error| {
            if error.kind() != io::ErrorKind::CrossesDevices {
                return Err(error);
            }
            // the drive has no trash of its own that can be made: carried to the home one
            let mark = self.record.len();
            // not part of the copy or move that may be making room here
            let (journal, resuming) = (self.journal.take(), std::mem::take(&mut self.resuming));
            let whole = self.move_item(path, &file);
            (self.journal, self.resuming) = (journal, resuming);
            // what did go stays recorded, so it can come back
            if !whole {
                return Err(io::Error::other("only part of it went to the trash"));
            }
            self.record.truncate(mark);
            Ok(())
        });
        if let Err(error) = moved {
            if fs::symlink_metadata(&file).is_err() {
                let _ = fs::remove_file(&info);
            }
            return Err(error);
        }
        let original = path.to_owned();
        self.record.push(Step::Trashed(Trashed { file, info, original, deleted }));
        Ok(())
    }

    pub(super) fn restore_all(&mut self, items: &[Trashed]) {
        self.record.label("restore", items.len());
        self.progress.items_total += items.len() as u64;
        for item in items {
            if !self.control.go() {
                break;
            }
            self.restore(item);
        }
    }

    pub(super) fn restore(&mut self, item: &Trashed) -> bool {
        let parent = parent_of(&item.original);
        let made = self.attempt(parent, |_| {
            // a link on a drive must not take what is restored off it
            if let Some(top) = drive_top(&item.file) {
                let there = parent.ancestors().find(|folder| folder.exists()).unwrap_or(parent);
                if !fs::canonicalize(there)?.starts_with(fs::canonicalize(top)?) {
                    return Err(io::Error::other("its old place leads off the drive"));
                }
            }
            fs::create_dir_all(parent)
        });
        if made.is_none() {
            return false;
        }
        let mark = self.record.len();
        let whole = self.move_item(&item.file, &item.original);
        if whole {
            let _ = fs::remove_file(&item.info);
        }
        // taken out of the trash, it is new where it lands: undoing trashes it again
        self.record.moved_become_created(mark, &item.file);
        whole
    }

    pub(super) fn delete_all(&mut self, paths: &[PathBuf]) {
        for path in paths {
            self.count(path);
        }
        for path in paths {
            if !self.control.go() {
                break;
            }
            if plain_name(path).is_none() {
                self.fail(path, "this can't be deleted");
                continue;
            }
            self.delete(path);
        }
    }

    pub(super) fn purge_all(&mut self, items: &[Trashed]) {
        for item in items {
            self.count(&item.file);
        }
        for item in items {
            if !self.control.go() {
                break;
            }
            if self.delete(&item.file) {
                let _ = fs::remove_file(&item.info);
            }
        }
    }

    /// Deletes `path` and all in it. Never follows a link, never goes into a mounted drive.
    fn delete(&mut self, path: &Path) -> bool {
        let Some(meta) = self.attempt(path, |_| fs::symlink_metadata(path)) else { return false };
        let parent = parent_of(path);
        let Some(device) = self.attempt(parent, |_| Ok(fs::metadata(parent)?.dev())) else {
            return false;
        };
        if meta.dev() != device || mounted(path) {
            self.fail(path, "a mounted drive is not deleted");
            return false;
        }
        // the folder it is in may be reached through a link; the item itself is never one
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let Some(parent) =
            self.attempt(parent, |_| Ok(rustix::fs::open(parent, flags, Mode::empty())?))
        else {
            return false;
        };
        let name = path.file_name().unwrap_or_default();
        let Ok(name) = std::ffi::CString::new(name.as_bytes()) else { return false };
        self.delete_at(&parent, &name, path, device)
    }

    fn delete_at(&mut self, parent: &OwnedFd, name: &CStr, path: &Path, device: u64) -> bool {
        self.at(path);
        let folder = is_folder(path);
        let done = self.attempt(path, |job| {
            if !folder {
                rustix::fs::unlinkat(parent, name, AtFlags::empty())?;
                return Ok(true);
            }
            let (handle, closed) = open_to_empty(parent, name, device)?;
            let mut names = Vec::new();
            for entry in rustix::fs::Dir::read_from(&handle)? {
                let name = entry?.file_name().to_owned();
                if name.as_bytes() != b"." && name.as_bytes() != b".." {
                    names.push(name);
                }
            }
            let mut whole = true;
            for child in names {
                if !job.control.go() {
                    whole = false;
                    break;
                }
                let below = path.join(OsStr::from_bytes(child.as_bytes()));
                whole &= job.delete_at(&handle, &child, &below, device);
            }
            if whole {
                rustix::fs::unlinkat(parent, name, AtFlags::REMOVEDIR)?;
            } else if let Some(mode) = closed {
                rustix::fs::fchmod(&handle, mode)?;
            }
            Ok(whole)
        });
        self.progress.items_done += 1;
        done.unwrap_or(false)
    }
}

/// Opens the folder `name` to delete what is in it. One of the user's own that keeps its owner
/// out, as caches and checkouts have them, is opened up for that, since it was said to go with
/// all in it; the mode it had is handed back, for when something in it stays.
fn open_to_empty(
    parent: &OwnedFd,
    name: &CStr,
    device: u64,
) -> io::Result<(OwnedFd, Option<Mode>)> {
    // through the parent's handle: a link put in its place meanwhile is refused
    let open = |how: OFlags| {
        let flags = how | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        match rustix::fs::openat2(parent, name, flags, Mode::empty(), ResolveFlags::NO_XDEV) {
            Err(Errno::NOSYS) => rustix::fs::openat(parent, name, flags, Mode::empty()),
            opened => opened,
        }
    };
    let mounted = || io::Error::other("a mounted drive is not deleted");
    let (handle, refused) = match open(OFlags::RDONLY) {
        Err(Errno::XDEV) => return Err(mounted()),
        // a handle that can only name it, which takes no permission
        Err(Errno::ACCESS) => (open(OFlags::PATH)?, true),
        opened => (opened?, false),
    };
    let found = rustix::fs::fstat(&handle)?;
    if found.st_dev != device {
        return Err(mounted());
    }
    let mode = Mode::from_raw_mode(found.st_mode);
    let own = found.st_uid == rustix::process::geteuid().as_raw();
    if mode.contains(Mode::RWXU) || !own {
        return if refused { Err(Errno::ACCESS.into()) } else { Ok((handle, None)) };
    }
    // by the handle, so that nothing put in its place meanwhile is changed
    let this = format!("/proc/self/fd/{}", handle.as_raw_fd());
    fs::set_permissions(this, Permissions::from_mode((mode | Mode::RWXU).bits()))?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    Ok((rustix::fs::openat(&handle, c".", flags, Mode::empty())?, Some(mode)))
}

fn device_of(path: &Path) -> io::Result<u64> {
    let mut at = path;
    loop {
        match fs::metadata(at) {
            Ok(meta) => return Ok(meta.dev()),
            Err(error) => at = at.parent().ok_or(error)?,
        }
    }
}

/// Whether `path` is, or lies in, this user's trash on some drive: by the name alone, so
/// that no drive is asked.
pub fn in_drive_trash(path: &Path) -> bool {
    let uid = rustix::process::getuid().as_raw().to_string();
    let own = format!(".Trash-{uid}");
    let mut shared = false;
    path.components().any(|part| {
        let name = part.as_os_str();
        let found = name == OsStr::new(&own) || shared && name == OsStr::new(&uid);
        shared = name == ".Trash";
        found
    })
}

/// The drive whose trash `file` lies in, when it is not the home trash.
fn drive_top(file: &Path) -> Option<&Path> {
    let uid = rustix::process::getuid().as_raw();
    let trash = file.parent()?.parent()?;
    let above = trash.parent()?;
    if trash.file_name()? == OsStr::new(&format!(".Trash-{uid}")) {
        Some(above)
    } else if above.file_name()? == ".Trash" && trash.file_name()? == OsStr::new(&uid.to_string()) {
        above.parent()
    } else {
        None
    }
}

/// The trash on the drive mounted at `top`, if one is there or can be made.
fn drive_trash(top: &Path) -> Option<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let shared = top.join(".Trash");
    let sticky = fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0);
    let trash =
        if sticky { shared.join(uid.to_string()) } else { top.join(format!(".Trash-{uid}")) };
    match fs::DirBuilder::new().mode(0o700).create(&trash) {
        Ok(()) => Some(trash),
        Err(_) => fs::symlink_metadata(&trash)
            .is_ok_and(|m| m.is_dir() && m.uid() == uid)
            .then_some(trash),
    }
}

/// Takes a name in the trash by making its info file, which only one program can do.
fn claim(
    trash: &Path,
    name: &OsStr,
    original: &Path,
    deleted: &str,
) -> io::Result<(PathBuf, PathBuf)> {
    let (files, infos) = (trash.join("files"), trash.join("info"));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder.create(&files)?;
    builder.create(&infos)?;
    let name = name.as_bytes();
    let dot = name.iter().rposition(|&b| b == b'.').filter(|&dot| dot > 0);
    let (stem, extension) = name.split_at(dot.unwrap_or(name.len()));
    for number in 1u32.. {
        let tail = if number == 1 { String::new() } else { format!(" ({number})") };
        let room = 255usize.saturating_sub(tail.len() + extension.len() + ".trashinfo".len());
        let mut taken = stem[..stem.len().min(room)].to_vec();
        taken.extend_from_slice(tail.as_bytes());
        taken.extend_from_slice(extension);
        let file = files.join(OsStr::from_bytes(&taken));
        if fs::symlink_metadata(&file).is_ok() {
            continue;
        }
        taken.extend_from_slice(b".trashinfo");
        let info = infos.join(OsString::from_vec(taken));
        match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info) {
            Ok(mut handle) => {
                let path = encode(original.as_os_str().as_bytes());
                let text = format!("[Trash Info]\nPath={path}\nDeletionDate={deleted}\n");
                handle.write_all(text.as_bytes())?;
                return Ok((file, info));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn encode(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for &byte in path {
        if byte.is_ascii_alphanumeric() || b"/-_.~!$&'()*+,;=:@".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn decode(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some((&first, mut tail)) = rest.split_first() {
        let hex = tail
            .get(..2)
            .and_then(|d| std::str::from_utf8(d).ok())
            .and_then(|d| u8::from_str_radix(d, 16).ok());
        match hex {
            Some(byte) if first == b'%' => {
                out.push(byte);
                tail = &tail[2..];
            }
            _ => out.push(first),
        }
        rest = tail;
    }
    out
}

fn local_time(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as libc::time_t;
    // SAFETY: an all-zero `tm` is a valid one for `localtime_r` to fill.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to live values of the types the call takes.
    unsafe { libc::localtime_r(&seconds, &mut tm) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drives_trash_is_known_by_its_name() {
        let uid = rustix::process::getuid().as_raw();
        for inside in [format!("/m/.Trash-{uid}/files/a"), format!("/m/.Trash/{uid}/files/a/b")] {
            assert!(in_drive_trash(Path::new(&inside)), "{inside}");
        }
        for outside in [format!("/m/{uid}/a"), "/m/.Trash/notes".into(), "/m/a.Trash-1".into()] {
            assert!(!in_drive_trash(Path::new(&outside)), "{outside}");
        }
    }

    #[test]
    fn a_place_that_hangs_holds_up_no_other_and_is_passed_by_until_it_is_back() {
        let release = Arc::new(Mutex::new(()));
        let places = || vec![PathBuf::from("/hangs"), PathBuf::from("/answers")];
        let read = |release: Arc<Mutex<()>>| {
            move |place: &Path, found: &mut dyn FnMut(PathBuf)| {
                found(place.to_owned());
                if place == Path::new("/hangs") {
                    drop(release.lock());
                    found(place.join("late"));
                }
            }
        };
        let held = release.lock().unwrap();
        let patience = Duration::from_millis(200);
        let mut first = gather(places(), patience, read(release.clone()));
        first.sort();
        assert_eq!(first, [Path::new("/answers"), Path::new("/hangs")]);
        let second = gather(places(), patience, read(release.clone()));
        assert_eq!(second, [Path::new("/answers")]);
        drop(held);
        let back = std::iter::repeat_with(|| gather(places(), patience, read(release.clone())));
        assert!(back.take(100).any(|found| {
            std::thread::sleep(Duration::from_millis(5));
            found.len() == 3
        }));
    }

    #[test]
    fn only_drives_are_looked_into_for_a_trash() {
        let table = b"sysfs /sys sysfs rw 0 0\nproc /proc proc rw 0 0\n\
            udev /dev devtmpfs rw 0 0\nshm /dev/shm tmpfs rw 0 0\n\
            /dev/a / ext4 rw 0 0\nsystemd-1 /mnt/auto autofs rw 0 0\n\
            portal /run/user/1/doc fuse.portal rw 0 0\n\
            host:/x /mnt/My\\040Net nfs4 rw 0 0\n";
        assert_eq!(mounts_of(table), [Path::new("/"), Path::new("/mnt/My Net")]);
    }

    #[test]
    fn a_path_with_any_bytes_comes_back_from_the_info_file() {
        let path: Vec<u8> = (1..=255).collect();
        assert_eq!(decode(encode(&path).as_bytes()), path);
        assert_eq!(unescape_mount(br"/run/media/My\040Disk"), b"/run/media/My Disk");
    }
}
