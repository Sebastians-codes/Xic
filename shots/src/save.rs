//! Where a picture comes from, and where what was made of it goes.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::open;
use crate::pixels::Pixels;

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

/// The endings of photos: what is made of one is saved as one, and is no file of many times its size.
const PHOTOS: [&str; 7] = ["jpg", "jpeg", "heic", "heif", "avif", "webp", "jxl"];

/// The file of what was made of the picture at `of`, and its ending.
pub fn packed(made: &Pixels, of: &Path) -> io::Result<(Vec<u8>, &'static str)> {
    let ending = of.extension().map(|ending| ending.to_string_lossy().to_lowercase());
    let is_photo = ending.is_some_and(|ending| PHOTOS.contains(&&*ending));
    // in a photo's file nothing can be seen through
    if is_photo && made.of.iter().all(|pixel| pixel >> 24 == 255) {
        return Ok((open::jpeg(made)?, "jpg"));
    }
    Ok((made.png().ok_or(io::ErrorKind::InvalidInput)?, "png"))
}

/// Saves what was made of the picture at `of` beside it, over nothing that is there.
pub fn beside(of: &Path, ending: &str, picture: &[u8]) -> io::Result<PathBuf> {
    let stem = of.file_stem().unwrap_or_default().to_string_lossy();
    // what was made of one that was made here is no "edited edited"
    let stem = stem.split(" edited").next().unwrap_or_default().to_owned();
    for number in 1.. {
        let name = match number {
            1 => format!("{stem} edited.{ending}"),
            _ => format!("{stem} edited {number}.{ending}"),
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
    let new = path.with_extension("new");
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
        let one = beside(&of, "png", b"one").unwrap();
        let two = beside(&one, "png", b"two").unwrap();
        assert_eq!(one, folder.0.join("xic-1 edited.png"));
        assert_eq!(two, folder.0.join("xic-1 edited 2.png"));
        again(&one, b"three").unwrap();
        let text = |path: &Path| fs::read_to_string(path).unwrap();
        assert_eq!([&of, &one, &two].map(|path| text(path)), ["the first", "three", "two"]);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3, "nothing else is left");
        assert!(beside(&folder.0.join("gone/a.png"), "png", b"x").is_err());
    }

    #[test]
    fn a_photo_is_saved_as_one_unless_it_can_be_seen_through() {
        let mut made = Pixels { w: 16, h: 8, of: vec![0xff40_6080; 128] };
        let ending = |made: &Pixels, of: &str| packed(made, Path::new(of)).unwrap().1;
        assert_eq!((ending(&made, "a.png"), ending(&made, "a")), ("png", "png"));
        if let Ok((bytes, ending)) = packed(&made, Path::new("b.JPG")) {
            assert!(ending == "jpg" && bytes.starts_with(&[0xff, 0xd8]));
        }
        made.of[0] = 0;
        assert_eq!(ending(&made, "b.JPG"), "png");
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
