//! App icons for launcher rows (freedesktop icon themes), loaded off the
//! main thread.
//!
//! The themes (the GTK icon theme, then `hicolor`, then `/usr/share/pixmaps`)
//! are indexed once — every icon under an `apps` directory, with its pixel
//! size — so a lookup is a hash probe, not a disk search. A PNG close to the
//! drawn size (2× for crispness) is preferred; SVG-only icons are rasterized
//! once with the system's `rsvg-convert` into `~/.cache/xiq/icons/` (no SVG
//! renderer linked into xiq). Decoding + scaling happen on a worker thread
//! that wakes the main `poll()` through a pipe when an icon is ready.

use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Premultiplied ARGB pixels, `size`×`size`.
pub type Pixels = Arc<Vec<u32>>;

/// One indexed icon file: its pixel size (`None` = scalable SVG).
#[derive(Clone, Debug, PartialEq)]
struct Found {
    path: PathBuf,
    size: Option<u32>,
}

/// name -> candidate files, best theme first.
type Index = HashMap<String, Vec<Found>>;

fn icon_theme() -> String {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "hicolor".into())
}

fn icon_bases() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut v = vec![home.join(".icons")];
    v.extend(crate::launcher::desktop::data_dirs().into_iter().map(|d| d.join("icons")));
    v
}

/// Pixel size from a theme path like `.../48x48/apps/x.png` or
/// `.../apps/48/x.png`; `None` for `scalable`.
fn size_of(path: &Path) -> Option<u32> {
    path.components().rev().skip(1).find_map(|c| {
        let s = c.as_os_str().to_str()?;
        let s = s.split('@').next()?; // 48x48@2 -> 48x48
        s.split('x').next()?.parse().ok()
    })
}

/// Every icon file in a theme (all categories — apps, places, legacy, ... —
/// since generic names like `system-file-manager` aren't under `apps`),
/// skipping monochrome symbolic variants and cursors.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        if p.is_dir() {
            if !name.contains("symbolic") && name != "cursors" {
                walk(&p, out);
            }
        } else if (name.ends_with(".png") || name.ends_with(".svg")) && !name.contains("-symbolic") {
            out.push(p);
        }
    }
}

/// `Inherits=` of a theme (from the first index.theme found).
fn inherits(theme: &str) -> Vec<String> {
    icon_bases()
        .iter()
        .find_map(|b| std::fs::read_to_string(b.join(theme).join("index.theme")).ok())
        .and_then(|t| {
            t.lines().find_map(|l| l.strip_prefix("Inherits=").map(|v| v.split(',').map(|s| s.trim().to_string()).collect()))
        })
        .unwrap_or_default()
}

/// Themes to search, in order: the GTK theme and everything it inherits
/// (depth-first, per the icon-theme spec), `hicolor`, then wide fallbacks.
fn theme_chain() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut stack = vec![icon_theme()];
    while let Some(t) = stack.pop() {
        if out.contains(&t) {
            continue;
        }
        let parents = inherits(&t);
        out.push(t);
        stack.extend(parents.into_iter().rev());
    }
    for t in ["hicolor", "breeze", "HighContrast"] {
        if !out.iter().any(|x| x == t) {
            out.push(t.into());
        }
    }
    out
}

/// Build the index (themes in priority order, then pixmaps).
fn build_index() -> Index {
    let mut idx: Index = HashMap::new();
    let mut add = |p: PathBuf, scalable_hint: bool| {
        let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().into_owned()) else { return };
        let size = if p.extension().is_some_and(|e| e == "svg") || scalable_hint { None } else { size_of(&p) };
        idx.entry(stem).or_default().push(Found { path: p, size });
    };
    for theme in theme_chain() {
        for base in icon_bases() {
            let mut files = Vec::new();
            walk(&base.join(&theme), &mut files);
            files.sort();
            for f in files {
                add(f, false);
            }
        }
    }
    for f in std::fs::read_dir("/usr/share/pixmaps").into_iter().flatten().flatten() {
        let p = f.path();
        if p.extension().is_some_and(|e| e == "png" || e == "svg") {
            add(p, false);
        }
    }
    idx
}

/// The best candidate for drawing at `px`: the smallest PNG ≥ px (sharp,
/// least work), else an SVG (scales cleanly), else the largest PNG (an
/// upscaled small bitmap is the last resort). Candidates are in
/// theme-priority order, so ties go to the preferred theme.
fn pick(cands: &[Found], px: u32) -> Option<&Found> {
    let pngs = || cands.iter().filter_map(|c| c.size.map(|s| (s, c)));
    pngs()
        .filter(|(s, _)| *s >= px)
        .min_by_key(|(s, _)| *s)
        .map(|(_, c)| c)
        .or_else(|| cands.iter().find(|c| c.size.is_none()))
        .or_else(|| pngs().max_by_key(|(s, _)| *s).map(|(_, c)| c))
}

/// Load `name` (theme name or absolute path) as `px`×`px` pixels.
fn load(idx: &Index, name: &str, px: u32) -> Option<Vec<u32>> {
    let path = if name.starts_with('/') {
        PathBuf::from(name)
    } else {
        pick(idx.get(name)?, px * 2)?.path.clone()
    };
    let png = if path.extension().is_some_and(|e| e == "svg") { rasterize(&path, px * 2)? } else { path };
    let img = crate::bar::art::decode(&std::fs::read(png).ok()?)?;
    Some(crate::bar::art::cover_square(&img, px))
}

/// SVG -> cached PNG via `rsvg-convert` (re-done if the SVG is newer).
fn rasterize(svg: &Path, px: u32) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let dir = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or(home.join(".cache")).join("xiq/icons");
    std::fs::create_dir_all(&dir).ok()?;
    let key = svg.to_string_lossy().replace('/', "_");
    let out = dir.join(format!("{key}-{px}.png"));
    let fresh = |o: &Path| -> Option<bool> {
        Some(std::fs::metadata(o).ok()?.modified().ok()? >= std::fs::metadata(svg).ok()?.modified().ok()?)
    };
    if fresh(&out) != Some(true) {
        let ok = std::process::Command::new("rsvg-convert")
            .args(["-w", &px.to_string(), "-h", &px.to_string(), "-o"])
            .arg(&out)
            .arg(svg)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return None;
        }
    }
    Some(out)
}

/// Background icon loading. Request names; finished icons come back
/// through `take()` after the wake fd fires.
pub struct Icons {
    tx: Sender<(String, String, u32)>,
    /// The size `get` loads at (the launcher's).
    px: u32,
    done: Receiver<(String, Option<Pixels>)>,
    wake: OwnedFd,
    /// Finished lookups (`None` = no icon for that name).
    pub cache: HashMap<String, Option<Pixels>>,
    pending: std::collections::HashSet<String>,
}

impl Icons {
    /// Start the worker; it indexes the themes first, then serves requests.
    pub fn spawn(px: u32) -> Option<Self> {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (tx, rx) = channel::<(String, String, u32)>();
        let (done_tx, done) = channel();
        std::thread::spawn(move || {
            let idx = build_index();
            // (cache key, icon name, size)
            for (key, name, size) in rx {
                let px = load(&idx, &name, size).map(Arc::new);
                if done_tx.send((key, px)).is_err() {
                    break;
                }
                unsafe { libc::write(wake_w.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
            }
        });
        Some(Self { tx, px, done, wake, cache: HashMap::new(), pending: Default::default() })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    /// The icon if loaded; otherwise ask for it (once) and return `None`.
    pub fn get(&mut self, name: &str) -> Option<Pixels> {
        let px = self.px;
        self.get_px(name, px)
    }

    /// The same at another size (the dock's bigger icons), from the same
    /// theme index.
    pub fn get_px(&mut self, name: &str, px: u32) -> Option<Pixels> {
        if name.is_empty() {
            return None;
        }
        let key = if px == self.px { name.to_string() } else { format!("{name}@{px}") };
        if let Some(v) = self.cache.get(&key) {
            return v.clone();
        }
        if self.pending.insert(key.clone()) {
            let _ = self.tx.send((key, name.to_string(), px));
        }
        None
    }

    /// Collect finished icons; true if any arrived (redraw).
    pub fn take(&mut self) -> bool {
        let mut sink = [0u8; 64];
        while unsafe { libc::read(self.wake.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
        let mut any = false;
        for (name, px) in self.done.try_iter() {
            self.pending.remove(&name);
            self.cache.insert(name, px);
            any = true;
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(path: &str, size: Option<u32>) -> Found {
        Found { path: path.into(), size }
    }

    #[test]
    fn sizes_from_theme_paths() {
        assert_eq!(size_of(Path::new("/usr/share/icons/hicolor/48x48/apps/x.png")), Some(48));
        assert_eq!(size_of(Path::new("/usr/share/icons/breeze/apps/64/x.png")), Some(64));
        assert_eq!(size_of(Path::new("/usr/share/icons/hicolor/32x32@2/apps/x.png")), Some(32));
        assert_eq!(size_of(Path::new("/usr/share/icons/hicolor/scalable/apps/x.svg")), None);
    }

    #[test]
    fn picks_the_nearest_png_at_or_above_the_size() {
        let c = [f("16", Some(16)), f("64", Some(64)), f("48", Some(48)), f("svg", None)];
        assert_eq!(pick(&c, 44).unwrap().path, PathBuf::from("48"));
        assert_eq!(pick(&c, 100).unwrap().path, PathBuf::from("svg"), "too-small PNGs lose to the SVG");
        assert_eq!(pick(&c[..3], 100).unwrap().path, PathBuf::from("64"), "else the largest PNG");
        assert_eq!(pick(&[f("svg", None)], 44).unwrap().path, PathBuf::from("svg"), "SVG fallback");
        assert!(pick(&[], 44).is_none());
    }
}


