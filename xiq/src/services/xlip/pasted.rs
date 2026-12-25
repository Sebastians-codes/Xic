//! Copies that are only pasted or dragged somewhere. Whoever takes one gets a
//! link to a file, so there has to be one: it lies out of the user's sight, in
//! the cache, and not for long. What the user saves lies among the clips.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long one is there at least. A program may read it only as the message
/// it was pasted into is sent.
const LASTS: Duration = Duration::from_secs(3600);

pub fn folder() -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = set("XDG_CACHE_HOME").or_else(|| Some(set("HOME")?.join(".cache")))?;
    Some(base.join("xiq/pasted"))
}

/// Which of the files, each with when it was last put to use, go now: all that
/// had their time but `held`, which can still be pasted.
fn stale(files: &[(PathBuf, SystemTime)], held: Option<&Path>, now: SystemTime) -> Vec<PathBuf> {
    let old = |used: &SystemTime| now.duration_since(*used).is_ok_and(|age| age >= LASTS);
    files.iter().filter(|(path, used)| old(used) && held != Some(path)).map(|(path, _)| path.clone()).collect()
}

/// Deletes what is no longer needed in `dir`, those that were never finished
/// too.
pub fn tidy(dir: &Path, held: Option<&Path>, now: SystemTime) {
    let Ok(all) = std::fs::read_dir(dir) else { return };
    let file = |e: std::fs::DirEntry| {
        let meta = e.metadata().ok().filter(|m| m.is_file())?;
        Some((e.path(), meta.modified().ok()?))
    };
    let files: Vec<_> = all.flatten().filter_map(file).collect();
    for path in stale(&files, held, now) {
        if let Err(e) = std::fs::remove_file(&path) {
            eprintln!("xiq: xlip could not delete {}: {e}", path.display());
        }
    }
}

/// It is pasted once more: its time begins anew.
pub fn renew(path: &Path, now: SystemTime) {
    let _ = std::fs::File::options().append(true).open(path).and_then(|f| f.set_modified(now));
}

/// Gives the file at `path` a second name, `to`: there it stays when the first
/// goes, and takes no room of its own. Not from one disk to another.
pub fn keep(path: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::hard_link(path, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);

    /// A folder that goes with the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("xiq-pasted-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accepts_those_that_had_their_time() {
        let now = SystemTime::UNIX_EPOCH + 100 * HOUR;
        let files = [("/p/a.mp4".into(), now - HOUR), ("/p/b.part".into(), now - 30 * HOUR)];
        assert_eq!(stale(&files, None, now), [PathBuf::from("/p/a.mp4"), "/p/b.part".into()]);
    }

    #[test]
    fn rejects_a_new_one_and_the_one_on_the_clipboard() {
        let now = SystemTime::UNIX_EPOCH + 100 * HOUR;
        // One of the future too: the clock was set back.
        let files = [("/p/a.mp4".into(), now - HOUR / 2), ("/p/b.mp4".into(), now - 30 * HOUR), ("/p/c.mp4".into(), now + HOUR)];
        assert!(stale(&files, Some(Path::new("/p/b.mp4")), now).is_empty());
    }

    #[test]
    fn one_that_is_saved_stays_when_the_pasted_one_goes() {
        let scratch = Scratch::new("saved");
        let (pasted, saved) = (scratch.0.join("pasted/a.mp4"), scratch.0.join("Clips/Shared/a.mp4"));
        std::fs::create_dir_all(pasted.parent().unwrap()).unwrap();
        std::fs::write(&pasted, b"a video").unwrap();
        keep(&pasted, &saved).unwrap();
        let made = std::fs::metadata(&pasted).unwrap().modified().unwrap();
        tidy(pasted.parent().unwrap(), None, made + HOUR / 2);
        assert!(pasted.exists());
        // Pasted again, it is there an hour more.
        renew(&pasted, made + HOUR / 2);
        tidy(pasted.parent().unwrap(), None, made + HOUR);
        assert!(pasted.exists());
        tidy(pasted.parent().unwrap(), Some(&pasted), made + 9 * HOUR);
        assert!(pasted.exists());
        tidy(pasted.parent().unwrap(), None, made + 9 * HOUR);
        assert!(!pasted.exists() && std::fs::read(&saved).unwrap() == b"a video");
        // Nothing is written over.
        assert!(keep(&saved, &saved).is_err());
    }
}
