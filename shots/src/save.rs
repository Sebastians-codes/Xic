//! Where a picture comes from, and where what was made of it goes.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::about::Keeps;
use crate::base::Base;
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

/// What a picture is saved as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Jpeg,
    Png,
    Webp,
}

/// Each with its name and the ending of its files.
pub const FORMATS: [(Format, &str, &str); 3] =
    [(Format::Jpeg, "JPEG", "jpg"), (Format::Png, "PNG", "png"), (Format::Webp, "WebP", "webp")];

impl Format {
    pub fn ending(self) -> &'static str {
        FORMATS[self as usize].2
    }

    /// The one that files with such an ending are of.
    pub fn by_ending(ending: &str) -> Option<Format> {
        let ending = ending.to_lowercase();
        let ending = if ending == "jpeg" { "jpg" } else { &ending };
        FORMATS.iter().find(|(.., of)| *of == ending).map(|(format, ..)| *format)
    }

    /// Whether there is less of the picture in a smaller file.
    pub fn has_quality(self) -> bool {
        self != Format::Png
    }
}

/// How a picture is saved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Export {
    /// Without one it is saved as what was opened, as far as that can be.
    pub format: Option<Format>,
    pub quality: i16,
    /// What is told of it beside its pixels.
    pub keeps: Keeps,
}

impl Default for Export {
    fn default() -> Self {
        Self { format: None, quality: 92, keeps: Keeps::All }
    }
}

/// The file of what was made of a picture, and its ending.
pub fn packed(made: &Pixels, of: &Base, export: Export) -> io::Result<(Vec<u8>, &'static str)> {
    let is_clear = made.of.iter().any(|pixel| pixel >> 24 < 255);
    let format = export.format.unwrap_or(match of.is_photo && !is_clear {
        true => Format::Jpeg,
        false => Format::Png,
    });
    let about = of.about.kept(export.keeps);
    let bytes = match format {
        Format::Jpeg => about.into_jpeg(open::jpeg(made, export.quality)?),
        Format::Png => about.into_png(made.png().ok_or(io::ErrorKind::InvalidInput)?),
        Format::Webp => {
            about.into_webp(open::webp(made, export.quality)?, [made.w, made.h], is_clear)
        }
    };
    Ok((bytes, format.ending()))
}

/// Writes a file that was not there.
pub fn new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes).and_then(|()| file.sync_all()).inspect_err(|_| {
        // half a picture is none
        let _ = fs::remove_file(path);
    })
}

/// Saves what was made of the picture at `of` beside it, over nothing that is there: as one that was
/// `edited`, or with the same name and another ending.
pub fn beside(of: &Path, edited: &str, ending: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let stem = of.file_stem().unwrap_or_default().to_string_lossy();
    // what was made of one that was made here is no "edited edited"
    let stem = stem.split(" edited").next().unwrap_or_default().to_owned();
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}{edited}.{ending}"),
            _ => format!("{stem}{edited} {number}.{ending}"),
        };
        let path = of.with_file_name(name);
        match new(&path, bytes) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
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
pub fn again(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let aside = path.with_file_name(format!(".{name}.{}", std::process::id()));
    new(&aside, bytes)?;
    fs::rename(&aside, path).inspect_err(|_| {
        let _ = fs::remove_file(&aside);
    })
}

/// How large a file is, as one says it.
pub fn heavy(bytes: usize) -> String {
    match bytes as f32 {
        of if of < 1e3 => format!("{bytes} bytes"),
        of if of < 1e5 => format!("{:.1} kB", of / 1e3),
        of if of < 1e6 => format!("{:.0} kB", of / 1e3),
        of if of < 1e8 => format!("{:.1} MB", of / 1e6),
        of => format!("{:.0} MB", of / 1e6),
    }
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
        let one = beside(&of, " edited", "png", b"one").unwrap();
        let two = beside(&one, " edited", "png", b"two").unwrap();
        assert_eq!(one, folder.0.join("xic-1 edited.png"));
        assert_eq!(two, folder.0.join("xic-1 edited 2.png"));
        again(&one, b"three").unwrap();
        let text = |path: &Path| fs::read_to_string(path).unwrap();
        assert_eq!([&of, &one, &two].map(|path| text(path)), ["the first", "three", "two"]);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 3, "nothing else is left");
        assert!(beside(&folder.0.join("gone/a.png"), " edited", "png", b"x").is_err());
        let layers = beside(&one, "", "shots", b"all").unwrap();
        assert_eq!(layers, folder.0.join("xic-1.shots"));
        assert!(new(&layers, b"x").is_err() && text(&layers) == "all");
    }

    #[test]
    fn a_photo_is_saved_as_one_unless_it_can_be_seen_through() {
        let mut made = Pixels { w: 16, h: 8, of: vec![0xff40_6080; 128] };
        let base = |is_photo| {
            let mut base = Base::new(made.clone());
            base.is_photo = is_photo;
            base
        };
        let (photo, other) = (base(true), base(false));
        let of = |made: &Pixels, base, export| packed(made, base, export);
        let usual = Export::default();
        assert_eq!(of(&made, &other, usual).unwrap().1, "png");
        if let Ok((bytes, ending)) = of(&made, &photo, usual) {
            assert!(ending == "jpg" && bytes.starts_with(&[0xff, 0xd8]));
        }
        made.of[0] = 0;
        assert_eq!(of(&made, &photo, usual).unwrap().1, "png");
        // as one wants it
        for (format, _, ending) in FORMATS {
            let export = Export { format: Some(format), ..usual };
            if let Ok((_, made)) = of(&made, &photo, export) {
                assert_eq!(made, ending);
            }
            assert_eq!(Format::by_ending(&ending.to_uppercase()), Some(format));
        }
        assert_eq!(
            (Format::by_ending("jpeg"), Format::by_ending("gif")),
            (Some(Format::Jpeg), None)
        );
    }

    #[test]
    fn how_heavy_it_is_is_said() {
        let said = [12, 1_260, 340_000, 2_410_000, 123_000_000].map(heavy);
        assert_eq!(said, ["12 bytes", "1.3 kB", "340 kB", "2.4 MB", "123 MB"]);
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
