//! What peeks out of a folder: its newest pictures and videos, looked for and painted on
//! threads of their own, only for the folders in view, and watched while they are held.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use qxtui::Size;
use qxtui::core::{Cancel, Picture};

use super::folder_art::{self, Pose, Tones};
use super::image::Image;
use super::kept::{Most, trim};
use super::lanes::{Lanes, Work};
use super::paint::PALE;
use crate::desktop::places::PlaceKind;
use crate::preview::{Edge, Failed, Thumb, Thumbs, Types, media};
use crate::read::{Watch, watch_folder};
use crate::settings::FolderPictures;

/// Pictures and videos looked at in a folder, and entries gone through for them; the newest
/// among these are good enough.
const LOOKED: usize = 4000;
const PASSED: usize = 100_000;
/// Pictures a folder shows.
const SHOWN: usize = 3;
/// Files tried for them, past which broken ones leave the folder with fewer.
const TRIED: usize = 8;

/// The folders held, and the bytes of the pictures in and of them.
const KEPT: Most = Most { count: 400, bytes: 48 << 20 };

/// How the pictures inside are to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Wish {
    pub size: Size,
    pub hidden: bool,
    /// Larger files are passed over; 0 for no limit.
    pub limit: u64,
    pub shown: FolderPictures,
}

/// A folder as it was when asked about.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Of {
    pub path: PathBuf,
    time: i64,
    wish: Wish,
    /// Counts the changes in it since it is held.
    change: u32,
}

impl Work for Of {
    type Thing = (PathBuf, Wish);

    fn thing(&self) -> Self::Thing {
        (self.path.clone(), self.wish)
    }
}

/// What a folder's own picture was made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub known: Option<PlaceKind>,
    pub size: Size,
    pub tones: Tones,
    /// How far up what is inside has come, and how far the folder is open, in steps.
    pub step: u8,
    pub open: u8,
    pub pale: bool,
}

impl Look {
    /// How far the folder is open.
    pub fn opened(self) -> f32 {
        f32::from(self.open) / super::views::STEPS
    }

    /// The folder looking so, with these photos in it.
    pub fn draw(self, photos: &[Image]) -> Image {
        let part = |step: u8| f32::from(step) / super::views::STEPS;
        let pose = Pose { rise: part(self.step), open: part(self.open) };
        let (w, h) = (self.size.w as usize, self.size.h as usize);
        let mut image = folder_art::folder(self.known, photos, pose, w, h, self.tones);
        if self.pale {
            image.fade(PALE, None);
        }
        image
    }
}

pub struct Held {
    /// What is asked about it.
    of: Of,
    /// The answer to that is there.
    known: bool,
    pub photos: Arc<[Image]>,
    /// How far up they have come.
    pub rise: f32,
    /// The folder's own picture, and what it was painted for; the latest asked for.
    pub made: Option<(Look, Picture)>,
    /// The one before it at another size, while the rows left on the screen still show that.
    left: Option<(Look, Picture)>,
    /// It has been painted since the photos were last found.
    fresh: bool,
    asked: Option<Look>,
    watch: Option<Watch>,
    /// When it was last in view, by [`Peeks::turn`].
    seen: u64,
}

impl Held {
    fn bytes(&self) -> usize {
        let own = self.made.iter().chain(&self.left);
        let own: usize = own.map(|(look, _)| 4 * (look.size.w * look.size.h) as usize).sum();
        own + self.photos.iter().map(|photo| photo.rgba.len()).sum::<usize>()
    }

    /// The folder's own picture, the one of this size if there is one.
    pub fn picture(&self, size: Size) -> Option<&Picture> {
        let mut all = self.made.iter().chain(&self.left);
        let fits = all.find(|(look, _)| look.size == size);
        fits.or(self.made.as_ref()).map(|(_, picture)| picture)
    }

    /// Whether its picture shows these photos, in the size last asked for.
    pub fn is_painted(&self) -> bool {
        let made = self.made.as_ref().map(|(look, _)| look.size);
        self.fresh && made.is_some() && made == self.asked.map(|look| look.size)
    }
}

/// What was found in a folder, and the watch that hears of changes in it from before it was
/// read.
pub struct Found {
    photos: Vec<Image>,
    watch: Option<Watch>,
}

/// What the threads tell the window.
pub enum News {
    Found(Of, Found),
    /// What only has to be fetched has been.
    Fetched,
    Stirred(PathBuf),
    Painted(PathBuf, Look, Image),
}

/// A picture has to be made first, or nobody waits for it any more.
struct Unmade;

type Told = Arc<dyn Fn(News) + Send + Sync>;

struct Job {
    path: PathBuf,
    look: Look,
    photos: Arc<[Image]>,
}

/// What waits for the painter.
#[derive(Default)]
struct Painting {
    wanted: Mutex<VecDeque<Job>>,
    more: Condvar,
}

impl Painting {
    fn wanted(&self) -> std::sync::MutexGuard<'_, VecDeque<Job>> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next(&self) -> Job {
        let mut wanted = self.wanted();
        loop {
            if let Some(one) = wanted.pop_front() {
                return one;
            }
            wanted = self.more.wait(wanted).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

#[derive(Default)]
pub struct Peeks {
    pub held: HashMap<PathBuf, Held>,
    /// Counts the times asked.
    turn: u64,
    lanes: Arc<Lanes<Of>>,
    painting: Arc<Painting>,
    /// The pictures of folders with nothing to show, which all look the same; `None` while one
    /// is on its way to the terminal.
    pub plain: HashMap<Look, Option<Picture>>,
}

impl Peeks {
    /// Starts the threads that look and the one that paints; `told` hears from them. `types`
    /// is asked about every file of a folder.
    pub fn start(
        &self,
        thumbs: &Thumbs,
        types: &Types,
        told: impl Fn(News) + Send + Sync + 'static,
    ) {
        let told: Told = Arc::new(told);
        let (cache, by_name, tell) = (thumbs.clone(), Arc::clone(types), Arc::clone(&told));
        let quick = move |of: &Of| {
            let kept =
                |file: &Path, _: &str, edge| cache.cached(file, edge).map(Some).ok_or(Unmade);
            look(of, &Cancel::default(), kept, &by_name, &tell).ok()
        };
        let (thumbs, types, tell) = (thumbs.clone(), Arc::clone(types), Arc::clone(&told));
        let at_once = thumbs.at_once();
        let slow = move |of: &Of, cancel: &Cancel| {
            let made = |file: &Path, mime: &str, edge| match thumbs.get(file, mime, edge, cancel) {
                Err(Failed::Cancelled) => Err(Unmade),
                made => Ok(made.ok()),
            };
            look(of, cancel, made, &types, &tell).ok()
        };
        let (tell, fetched) = (Arc::clone(&told), Arc::clone(&told));
        let tell = move |of, found| tell(News::Found(of, found));
        self.lanes.start(at_once, quick, slow, tell, move || fetched(News::Fetched));
        let painting = Arc::clone(&self.painting);
        std::thread::spawn(move || {
            loop {
                let Job { path, look, photos } = painting.next();
                told(News::Painted(path, look, look.draw(&photos)));
            }
        });
    }

    /// Asks about those of `folders`, each with its time of change, that are new or changed, the
    /// first of them first.
    pub fn want(&mut self, folders: Vec<(PathBuf, i64)>, wish: Wish) {
        self.turn += 1;
        let mut waiting = Vec::new();
        for (path, time) in folders {
            let held = self.held.entry(path.clone()).or_insert_with(|| Held {
                of: Of { path, time, wish, change: 0 },
                known: false,
                photos: [].into(),
                rise: 1.0,
                made: None,
                left: None,
                fresh: false,
                asked: None,
                watch: None,
                seen: 0,
            });
            held.seen = self.turn;
            // what it shows stays until the new has been found
            if (held.of.time, held.of.wish) != (time, wish) {
                (held.of.time, held.of.wish, held.known) = (time, wish, false);
            }
            if !held.known {
                waiting.push(held.of.clone());
            }
        }
        self.lanes.want(&waiting);
        trim(&mut self.held, self.turn, &KEPT, |held| (held.seen, held.bytes()));
    }

    /// Whether some folder that only has to be looked into hasn't been.
    pub fn is_fetching(&self) -> bool {
        self.lanes.is_fetching()
    }

    /// Has a folder asked about once more when it is next in view, after something changed in it.
    pub fn again(&mut self, path: &Path) {
        if let Some(held) = self.held.get_mut(path) {
            held.of.change += 1;
            held.known = false;
        }
    }

    /// Takes in what was found, and says whether the folder had nothing to show before. What was
    /// found before it changed is shown until it has been looked into again.
    pub fn made(&mut self, of: &Of, found: Found) -> bool {
        let Some(held) = self.held.get_mut(&of.path).filter(|held| held.of.wish == of.wish) else {
            return false;
        };
        let Found { photos, watch } = found;
        let first = held.photos.is_empty() && !photos.is_empty();
        held.known = held.of == *of;
        held.watch = watch;
        held.photos = photos.into();
        (held.asked, held.fresh) = (None, false);
        if held.photos.is_empty() {
            (held.made, held.left) = (None, None);
        }
        first
    }

    /// Takes in a folder's own picture. With `leaving` rows on the screen, the one of another
    /// size stays for them.
    pub fn painted(&mut self, path: &Path, look: Look, picture: Picture, leaving: bool) {
        // the folder may have lost what it shows since this was asked for
        let Some(held) = self.with_photos(path) else { return };
        held.fresh = true;
        let before = held.made.replace((look, picture));
        if leaving && before.as_ref().is_some_and(|(before, _)| before.size != look.size) {
            held.left = before;
        }
    }

    /// Takes in the picture of a folder with nothing to show. Those in other colours go for it, but
    /// one in the colours of `now` stays, where this is late.
    pub fn plain_came(&mut self, look: Look, picture: Picture, now: Tones) {
        let alike = |one: &Look| *one == Look { tones: one.tones, ..look };
        let is_late = look.tones != now
            && self.plain.get(&Look { tones: now, ..look }).is_some_and(Option::is_some);
        if is_late {
            self.plain.remove(&look);
            return;
        }
        self.plain.retain(|one, picture| picture.is_none() || !alike(one));
        self.plain.insert(look, Some(picture));
    }

    /// The rows that were left on the screen are gone.
    pub fn left(&mut self) {
        self.held.values_mut().for_each(|held| held.left = None);
    }

    /// The folder, while it has something to show.
    fn with_photos(&mut self, path: &Path) -> Option<&mut Held> {
        self.held.get_mut(path).filter(|held| !held.photos.is_empty())
    }

    /// Has the picture of a folder with something to show painted, unless it has been asked for.
    /// `look` is told how far up the photos are. One that waits to be painted is replaced, so a
    /// slow painter leaves steps out.
    pub fn paint(&mut self, path: &Path, look: impl FnOnce(f32) -> Look) {
        let Some(held) = self.with_photos(path) else { return };
        let look = look(held.rise);
        if held.asked == Some(look) {
            return;
        }
        held.asked = Some(look);
        let job = Job { path: path.to_owned(), look, photos: Arc::clone(&held.photos) };
        let mut wanted = self.painting.wanted();
        match wanted.iter_mut().find(|one| one.path == job.path) {
            Some(one) => *one = job,
            None => wanted.push_back(job),
        }
        self.painting.more.notify_one();
    }

    /// Gives up what was asked about.
    pub fn rest(&self) {
        self.lanes.want(&[]);
    }

    pub fn forget(&mut self) {
        self.rest();
        self.painting.wanted().clear();
        self.held.clear();
    }
}

/// The pictures of the folder at `path`, for one who wants them once.
pub(super) fn photos(
    path: &Path,
    wish: Wish,
    thumbs: &Thumbs,
    types: &Types,
    cancel: &Cancel,
) -> Vec<Image> {
    let of = Of { path: path.to_owned(), time: 0, wish, change: 0 };
    let made = |file: &Path, mime: &str, edge| match thumbs.get(file, mime, edge, cancel) {
        Err(Failed::Cancelled) => Err(Unmade),
        made => Ok(made.ok()),
    };
    let told: Told = Arc::new(|_| {});
    look(&of, cancel, made, types, &told).map_or_else(|_| Vec::new(), |found| found.photos)
}

/// What the folder shows. No access, or a picture that can't be read, is nothing to show.
/// `thumb` gets the small picture of a file, or ends it.
fn look(
    of: &Of,
    cancel: &Cancel,
    thumb: impl Fn(&Path, &str, Edge) -> Result<Option<Thumb>, Unmade>,
    types: &Types,
    told: &Told,
) -> Result<Found, Unmade> {
    let Wish { size, hidden, limit, shown } = of.wish;
    let nothing = Found { photos: Vec::new(), watch: None };
    let far = || {
        let mounts = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
        leads_far(&mounts, &of.path)
    };
    if shown == FolderPictures::Never || shown == FolderPictures::Local && far() {
        return Ok(nothing);
    }
    let (path, stirred) = (of.path.clone(), AtomicBool::new(false));
    let heard = Arc::clone(told);
    // once is enough: looking again brings a new watch
    let watch = watch_folder(&of.path, move |_| {
        if !stirred.swap(true, Ordering::Relaxed) {
            heard(News::Stirred(path.clone()));
        }
    });
    let edge = Edge::filling(size.w.max(size.h));
    let mut thumbs = Vec::new();
    for (file, mime) in newest(&of.path, hidden, limit, types).unwrap_or_default() {
        if thumbs.len() == SHOWN {
            break;
        }
        thumbs.extend(thumb(&file, &mime, edge)?);
    }
    let mut photos = Vec::new();
    for thumb in thumbs {
        match media::cover(thumb.png, size, cancel) {
            Ok(rgba) => photos.push(Image { w: size.w as usize, h: size.h as usize, rgba }),
            Err(Failed::Cancelled) => return Err(Unmade),
            Err(_) => {}
        }
    }
    Ok(Found { photos, watch: watch.ok() })
}

/// The pictures and videos directly in `folder`, the lately changed first, with their types.
/// Links are passed over: what they lead to is not the folder's own.
fn newest(
    folder: &Path,
    hidden: bool,
    limit: u64,
    types: &Types,
) -> io::Result<Vec<(PathBuf, String)>> {
    let unlisted = if hidden { Vec::new() } else { listed_hidden(folder) };
    let mut found = Vec::new();
    let mut looked = 0;
    for entry in std::fs::read_dir(folder)?.take(PASSED) {
        if looked == LOOKED {
            break;
        }
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        if !hidden && (name.as_bytes().starts_with(b".") || unlisted.contains(&name)) {
            continue;
        }
        // nothing that leads elsewhere is even asked about
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        let mime = types(&path);
        if !mime.starts_with("image/") && !mime.starts_with("video/") {
            continue;
        }
        looked += 1;
        let Ok(about) = entry.metadata() else { continue };
        if limit == 0 || about.len() <= limit {
            found.push(((about.mtime(), about.mtime_nsec()), path, mime));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(found.into_iter().take(TRIED).map(|(_, path, mime)| (path, mime)).collect())
}

/// The names the folder's `.hidden` file lists.
fn listed_hidden(folder: &Path) -> Vec<OsString> {
    let path = folder.join(".hidden");
    let small = path.symlink_metadata().is_ok_and(|about| about.is_file() && about.len() < 1 << 16);
    let text = if small { std::fs::read(path).unwrap_or_default() } else { Vec::new() };
    let lines = text.split(|&b| b == b'\n').filter(|line| !line.is_empty());
    lines.map(|line| OsString::from_vec(line.to_vec())).collect()
}

/// Whether `path`, links followed, lies on or passes through a network or a phone. Each part is
/// judged before it is touched, since touching it may already reach out.
fn leads_far(mountinfo: &[u8], path: &Path) -> bool {
    let parts = |path: &Path| -> Vec<OsString> {
        path.components().map(|part| part.as_os_str().to_owned()).collect()
    };
    let mut rest: VecDeque<OsString> = parts(path).into();
    let mut at = PathBuf::new();
    let mut links = 0;
    while let Some(part) = rest.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::ParentDir) => {
                at.pop();
                continue;
            }
            Some(Component::CurDir) | None => continue,
            _ => at.push(&part),
        }
        if remote(mountinfo, &at) {
            return true;
        }
        let Ok(target) = std::fs::read_link(&at) else { continue };
        links += 1;
        // links without end lead nowhere worth reading
        if links > 40 {
            return true;
        }
        at.pop();
        for part in parts(&target).into_iter().rev() {
            rest.push_front(part);
        }
    }
    false
}

/// Whether `path` lies on a network or a phone, by the mount that holds it.
fn remote(mountinfo: &[u8], path: &Path) -> bool {
    let mut held: Option<(usize, bool)> = None;
    for line in mountinfo.split(|&b| b == b'\n') {
        let mut parts = line.split(|&b| b == b' ');
        let Some(at) = parts.nth(4) else { continue };
        let Some(kind) = parts.skip_while(|&part| part != b"-").nth(1) else { continue };
        let at = PathBuf::from(OsString::from_vec(unescaped(at)));
        let length = at.as_os_str().len();
        // of two on the same place the later lies on top
        if path.starts_with(&at) && held.is_none_or(|(most, _)| length >= most) {
            held = Some((length, far_kind(kind)));
        }
    }
    held.is_some_and(|(_, far)| far)
}

/// Every file system in user space counts as far unless it is known to hold what is on this
/// computer; one not mounted yet would be by reading it.
fn far_kind(kind: &[u8]) -> bool {
    const FAR: &[&[u8]] = &[
        b"nfs",
        b"nfs4",
        b"cifs",
        b"smb3",
        b"smbfs",
        b"davfs",
        b"ceph",
        b"glusterfs",
        b"lustre",
        b"ncpfs",
        b"coda",
        b"afs",
        b"9p",
        b"autofs",
        b"fuse",
    ];
    const NEAR: &[&[u8]] = &[
        b"bindfs",
        b"cryfs",
        b"encfs",
        b"fuse-overlayfs",
        b"gocryptfs",
        b"mergerfs",
        b"ntfs-3g",
        b"unionfs",
    ];
    match kind.strip_prefix(b"fuse.") {
        Some(user) => !NEAR.contains(&user),
        None => FAR.contains(&kind),
    }
}

/// A mount point as the table writes it, with a blank and its like as three octal digits.
pub(super) fn unescaped(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((&first, after)) = rest.split_first() {
        let code = (first == b'\\')
            .then(|| after.get(..3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                rest = &after[3..];
            }
            None => {
                out.push(first);
                rest = after;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;
    use std::fs::FileTimes;
    use std::time::{Duration, SystemTime};

    fn types() -> Types {
        Arc::new(|path: &Path| {
            match path.extension().and_then(|e| e.to_str()) {
                Some("jpg") => "image/jpeg",
                Some("mp4") => "video/mp4",
                _ => "text/plain",
            }
            .to_owned()
        })
    }

    fn file(folder: &Folder, name: &str, age: u64) {
        let path = folder.0.join(name);
        std::fs::write(&path, b"x").unwrap();
        let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_times(FileTimes::new().set_modified(then)).unwrap();
    }

    fn names(folder: &Path, hidden: bool, limit: u64) -> Vec<String> {
        let found = newest(folder, hidden, limit, &types()).unwrap();
        found
            .into_iter()
            .map(|(path, _)| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn the_newest_pictures_and_videos_directly_inside() {
        let f = Folder::new();
        for (name, age) in
            [("old.jpg", 50), ("new.jpg", 1), ("film.mp4", 2), ("note.txt", 0), (".dot.jpg", 0)]
        {
            file(&f, name, age);
        }
        file(&f, "listed.jpg", 3);
        std::fs::write(f.0.join(".hidden"), "listed.jpg\n").unwrap();
        std::fs::create_dir(f.0.join("folder.jpg")).unwrap();
        std::os::unix::fs::symlink(f.0.join("new.jpg"), f.0.join("link.jpg")).unwrap();
        assert_eq!(names(&f.0, false, 0), ["new.jpg", "film.mp4", "old.jpg"]);
        let all = [".dot.jpg", "new.jpg", "film.mp4", "listed.jpg", "old.jpg"];
        assert_eq!(names(&f.0, true, 0), all);
        std::fs::write(f.0.join("large.jpg"), vec![0; 100]).unwrap();
        assert!(!names(&f.0, false, 50).contains(&"large.jpg".to_owned()));
        for n in 0..TRIED + 3 {
            file(&f, &format!("more{n}.jpg"), 100);
        }
        assert_eq!(names(&f.0, false, 1).len(), TRIED);
        assert!(newest(&f.0.join("gone"), false, 0, &types()).is_err());
    }

    #[test]
    fn what_lies_on_a_network_or_a_phone() {
        let mounts = b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
            30 22 0:40 / /run/user/1000/gvfs rw shared:1 - fuse.gvfsd-fuse gvfsd-fuse rw\n\
            31 22 0:41 / /mnt/nas\\040box rw - nfs4 nas:/a rw\n\
            32 31 8:2 / /mnt/nas\\040box/usb rw - vfat /dev/sdb1 rw\n\
            33 22 0:42 / /mnt/n rw - fuse.sshfs me@n: rw\n";
        let far = |path: &str| remote(mounts, Path::new(path));
        assert!(far("/run/user/1000/gvfs/mtp:host=phone/DCIM"));
        assert!(far("/mnt/nas box/films"));
        assert!(far("/mnt/n"));
        assert!(!far("/mnt/nas box/usb/a"));
        assert!(!far("/mnt/nas"));
        assert!(!far("/home/me/Pictures"));
        for (kind, away) in [
            ("autofs", true),
            ("fuse.s3fs", true),
            ("fuse.go-mtpfs", true),
            ("fuse.mergerfs", false),
            ("fuseblk", false),
            ("btrfs", false),
        ] {
            assert_eq!(far_kind(kind.as_bytes()), away, "{kind}");
        }
    }

    #[test]
    fn a_link_that_leads_away_is_as_far_as_where_it_leads() {
        let f = Folder::new();
        let at = f.0.canonicalize().unwrap();
        let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, at.join(name)).unwrap();
        for folder in ["nas/films", "near"] {
            std::fs::create_dir_all(at.join(folder)).unwrap();
        }
        link(&at.join("nas"), "direct");
        link(Path::new("../direct/films"), "near/twice");
        link(&at.join("near"), "home");
        link(Path::new("round"), "round");
        let mounts =
            format!("1 0 0:1 / / rw - ext4 a rw\n2 1 0:2 / {}/nas rw - nfs4 b rw\n", at.display());
        let far = |path: &str| leads_far(mounts.as_bytes(), &at.join(path));
        for away in ["nas", "direct", "direct/films", "near/twice", "home/twice", "round"] {
            assert!(far(away), "{away}");
        }
        for here in ["near", "home", "missing", "nas/.."] {
            assert_eq!(far(here), here == "nas/..", "{here}");
        }
    }

    #[test]
    fn a_changed_folder_is_asked_about_again_and_shows_on_meanwhile() {
        let mut peeks = Peeks::default();
        let wish =
            Wish { size: Size::new(40, 30), hidden: false, limit: 0, shown: FolderPictures::Local };
        let path = |name: &str| PathBuf::from(name);
        let queued = |peeks: &Peeks| -> Vec<PathBuf> {
            peeks.lanes.all().into_iter().map(|of| of.path).collect()
        };
        peeks.want(vec![(path("a"), 1), (path("b"), 1)], wish);
        // the first is taken first
        assert_eq!(queued(&peeks), [path("a"), path("b")]);
        let first = peeks.lanes.all().swap_remove(0);
        let image = || Found { photos: vec![Image::new(1, 1)], watch: None };
        let none = || Found { photos: Vec::new(), watch: None };
        assert!(peeks.made(&first, image()));
        peeks.want(vec![(path("a"), 1)], wish);
        assert_eq!((queued(&peeks), peeks.held.len()), (Vec::new(), 2));
        // changed: asked again, and what it showed stays meanwhile
        peeks.want(vec![(path("a"), 2)], wish);
        assert_eq!((queued(&peeks), peeks.held[&path("a")].photos.len()), (vec![path("a")], 1));
        let other = Of { wish: Wish { hidden: true, ..wish }, ..first.clone() };
        assert!(!peeks.made(&other, none()), "nobody wants that any more");
        assert!(peeks.with_photos(&path("a")).is_some());
        // the last photo is gone: a picture still being painted comes too late
        let second = peeks.lanes.all().swap_remove(0);
        assert!(!peeks.made(&second, none()));
        assert!(peeks.with_photos(&path("a")).is_none());
        peeks.want(Vec::new(), wish);
        assert_eq!((queued(&peeks), peeks.held.len()), (Vec::new(), 2), "gone back to soon");
        peeks.forget();
        assert!(!peeks.made(&first, image()), "forgotten");
    }

    #[test]
    fn a_shown_folder_is_told_of_once_and_asked_about_again() {
        let f = Folder::new();
        let (told, heard) = std::sync::mpsc::channel();
        let told: Told = Arc::new(move |news| {
            if let News::Stirred(path) = news {
                told.send(path).unwrap();
            }
        });
        let wish = Wish {
            size: Size::new(40, 30),
            hidden: false,
            limit: 0,
            shown: FolderPictures::Always,
        };
        let of = Of { path: f.0.clone(), time: 1, wish, change: 0 };
        let Ok(found) = look(&of, &Cancel::default(), |_, _, _| Ok(None), &types(), &told) else {
            panic!()
        };
        for name in ["one", "two"] {
            std::fs::write(f.0.join(name), "x").unwrap();
        }
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), f.0);
        assert!(heard.recv_timeout(Duration::from_millis(50)).is_err());

        let mut peeks = Peeks::default();
        peeks.again(&f.0);
        let want = |peeks: &mut Peeks| {
            peeks.want(vec![(f.0.clone(), 1)], wish);
            peeks.lanes.all()
        };
        assert_eq!(want(&mut peeks), std::slice::from_ref(&of), "again of one not held is nothing");
        assert!(!peeks.made(&of, found), "nothing to show");
        assert!(want(&mut peeks).is_empty());
        peeks.again(&f.0);
        let changed = want(&mut peeks);
        assert_eq!(changed.len(), 1);
        assert!(changed[0] != of);
    }

    #[test]
    fn a_folder_that_changes_all_the_time_shows_what_was_found_and_is_asked_again() {
        let mut peeks = Peeks::default();
        let wish =
            Wish { size: Size::new(40, 30), hidden: false, limit: 0, shown: FolderPictures::Local };
        let path = PathBuf::from("a");
        let want = |peeks: &mut Peeks, time| {
            peeks.want(vec![(path.clone(), time)], wish);
            peeks.lanes.all()
        };
        let asked = want(&mut peeks, 1).swap_remove(0);
        peeks.again(&path);
        let after = want(&mut peeks, 2).swap_remove(0);
        assert!(after != asked);
        assert!(peeks.made(&asked, Found { photos: vec![Image::new(1, 1)], watch: None }));
        assert!(peeks.with_photos(&path).is_some());
        assert_eq!(want(&mut peeks, 2), std::slice::from_ref(&after), "it has changed since");
        assert!(!peeks.made(&after, Found { photos: Vec::new(), watch: None }));
        assert!(want(&mut peeks, 2).is_empty());
        assert!(peeks.with_photos(&path).is_none());
    }
}
