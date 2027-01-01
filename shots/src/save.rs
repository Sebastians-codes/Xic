//! Where a picture comes from, and where what was made of it goes.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Where xic puts its screenshots.
pub fn folder(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let pictures = set("XDG_PICTURES_DIR").or_else(|| Some(set("HOME")?.join("Pictures")));
    Some(pictures?.join("Screenshots"))
}

fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("png"))
}

/// The picture that came there last.
pub fn newest(folder: &Path) -> Option<PathBuf> {
    let made = |path: &PathBuf| -> Option<SystemTime> { fs::metadata(path).ok()?.modified().ok() };
    let all = fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path());
    all.filter(|path| is_picture(path)).max_by_key(made)
}

/// Saves what was made of the picture at `of` beside it, over nothing that is there.
pub fn beside(of: &Path, picture: &[u8]) -> io::Result<PathBuf> {
    let stem = of.file_stem().unwrap_or_default().to_string_lossy();
    // what was made of one that was made here is no "edited edited"
    let stem = stem.split(" edited").next().unwrap_or_default().to_owned();
    for number in 1.. {
        let name = match number {
            1 => format!("{stem} edited.png"),
            _ => format!("{stem} edited {number}.png"),
        };
        let path = of.with_file_name(name);
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = file.write_all(picture) {
            // half a picture is none
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Where a picture is, its name first: that is what there is always room for.
pub fn told(path: &Path, home: Option<&Path>) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let folder = path.parent().unwrap_or(path);
    let at_home = home.and_then(|home| folder.strip_prefix(home).ok());
    match at_home {
        Some(below) if below.as_os_str().is_empty() => format!("{name} in ~"),
        Some(below) => format!("{name} in ~/{}", below.display()),
        None => format!("{name} in {}", folder.display()),
    }
}

/// Saves it again where this very program saved it before, whole or not at all.
pub fn again(path: &Path, picture: &[u8]) -> io::Result<()> {
    let new = path.with_extension("png.new");
    fs::write(&new, picture).and_then(|()| fs::rename(&new, path)).inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("shots-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).unwrap();
            Self(at)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn what_is_made_goes_beside_and_over_nothing() {
        let folder = Folder::new("beside");
        let of = folder.0.join("xic-1.png");
        fs::write(&of, "the first").unwrap();
        let one = beside(&of, b"one").unwrap();
        let two = beside(&one, b"two").unwrap();
        assert_eq!(one, folder.0.join("xic-1 edited.png"));
        assert_eq!(two, folder.0.join("xic-1 edited 2.png"));
        again(&one, b"three").unwrap();
        let text = |path: &Path| fs::read_to_string(path).unwrap();
        assert_eq!([&of, &one, &two].map(|path| text(path)), ["the first", "three", "two"]);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3, "nothing else is left");
        assert!(beside(&folder.0.join("gone/a.png"), b"x").is_err());
    }

    #[test]
    fn the_newest_picture_is_found_where_xic_puts_them() {
        let home = |name: &str| (name == "HOME").then(|| "/home/me".to_owned());
        assert_eq!(folder(home).unwrap(), Path::new("/home/me/Pictures/Screenshots"));
        let at = Folder::new("newest");
        assert_eq!(newest(&at.0), None);
        for (name, seconds) in [("a.png", 20), ("b.png", 90), ("c.png", 50), ("d.txt", 99)] {
            let file = fs::File::create(at.0.join(name)).unwrap();
            let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            file.set_modified(when).unwrap();
        }
        assert_eq!(newest(&at.0), Some(at.0.join("b.png")));
    }

    #[test]
    fn it_is_told_by_its_name_first() {
        let home = Some(Path::new("/home/me"));
        let of = |path: &str| told(Path::new(path), home);
        assert_eq!(of("/home/me/Pictures/Screenshots/a.png"), "a.png in ~/Pictures/Screenshots");
        assert_eq!(
            (of("/home/me/a.png"), of("/tmp/a.png")),
            ("a.png in ~".into(), "a.png in /tmp".into())
        );
    }
}
