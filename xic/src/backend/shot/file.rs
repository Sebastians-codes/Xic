//! Where screenshots are saved, and under which name.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::backend::cpu_time::Date;

/// As many in one second get a name.
const MOST: u32 = 100;

/// `Screenshots` in the user's folder of pictures.
pub fn folder() -> io::Result<PathBuf> {
    let variable = |name| std::env::var_os(name).filter(|v: &OsString| !v.is_empty());
    let pictures = variable("XDG_PICTURES_DIR").map(PathBuf::from);
    let pictures = pictures.or_else(|| Some(PathBuf::from(variable("HOME")?).join("Pictures")));
    let pictures = pictures.ok_or_else(|| io::Error::other("there is no home folder"))?;
    Ok(pictures.join("Screenshots"))
}

/// Saves a picture taken at `date` in `folder`, over nothing that is there.
pub fn save(folder: &Path, date: Date, picture: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = date;
    let name = format!("xic-{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}");
    for number in 1..=MOST {
        let path = folder.join(match number {
            1 => format!("{name}.png"),
            _ => format!("{name}-{number}.png"),
        });
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = file.write_all(picture) {
            // Half a picture is none.
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        return Ok(path);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn two_of_one_second_are_both_kept() {
        let dir = Scratch::beside_the_tests("shots");
        let folder = dir.join("Pictures/Screenshots");
        let date = Date {
            year: 2026,
            month: 1,
            day: 2,
            hour: 3,
            minute: 4,
            second: 5,
        };
        let one = save(&folder, date, b"one").unwrap();
        let two = save(&folder, date, b"two").unwrap();
        assert_eq!(one, folder.join("xic-20260102-030405.png"));
        assert_eq!(two, folder.join("xic-20260102-030405-2.png"));
        assert_eq!(fs::read(one).unwrap(), b"one");
        assert_eq!(fs::read(two).unwrap(), b"two");
    }

    #[test]
    fn a_folder_that_cannot_be_is_an_error() {
        let dir = Scratch::beside_the_tests("shots");
        fs::write(dir.join("Pictures"), "a file").unwrap();
        let folder = dir.join("Pictures/Screenshots");
        assert!(save(&folder, Date::default(), b"one").is_err());
    }
}
