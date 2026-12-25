//! Where clips are saved, and under which name.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clip::h264::Parameters;
use clip::mp4::{self, Sample, Sound, Track};
use clip::ring::Ring;

use super::hear::{Heard, Hearing};
use crate::backend::cpu_time::Date;

/// As many in one second get a name.
const MOST: u32 = 100;
/// What a recording's file ends with while it is written; xlip knows it too,
/// and makes a clip of one whose recorder is gone.
pub const GROWING: &str = "recording";
/// Letters of the game's title in a name.
const LONGEST: usize = 60;

/// `name` in the folder that `variable` says, or in the user's `usual` one.
fn under(variable: &str, usual: &str, name: &str) -> io::Result<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v: &OsString| !v.is_empty());
    let own = set(variable).map(PathBuf::from);
    let own = own.or_else(|| Some(PathBuf::from(set("HOME")?).join(usual)));
    let own = own.ok_or_else(|| io::Error::other("there is no home folder"))?;
    Ok(own.join(name))
}

/// `Clips` in the user's folder of videos.
pub fn folder() -> io::Result<PathBuf> {
    under("XDG_VIDEOS_DIR", "Videos", "Clips")
}

/// `Recordings` in the user's folder of music, where xlip looks for sound.
pub fn sounds() -> io::Result<PathBuf> {
    under("XDG_MUSIC_DIR", "Music", "Recordings")
}

/// The game's title as part of a file's name anywhere.
fn plain(title: &str) -> String {
    let good = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    let kept: String = title.chars().filter(|&c| good(c)).take(LONGEST).collect();
    let words: Vec<_> = kept.split_whitespace().collect();
    match words.is_empty() {
        true => "Game".to_owned(),
        false => words.join(" "),
    }
}

fn name(title: &str, date: &Date) -> String {
    let Date {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = date;
    let title = plain(title);
    format!("{title} {year:04}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02}")
}

/// What a clip is made from.
pub struct Clip<'a> {
    pub ring: &'a Ring,
    pub length: Duration,
    pub size: (u32, u32),
    pub parameters: &'a Parameters,
    pub rate: u32,
    pub hearing: Option<&'a Hearing>,
}

impl Clip<'_> {
    fn write(&self, file: &File) -> io::Result<()> {
        let pictures = self.ring.last(self.length);
        let samples: Vec<_> = pictures
            .clone()
            .map(|p| Sample {
                length: p.length(),
                key: p.key,
                at: p.at,
            })
            .collect();
        let side = |s: u32| u16::try_from(s).map_err(io::Error::other);
        let track = Track {
            width: side(self.size.0)?,
            height: side(self.size.1)?,
            parameters: self.parameters,
            refresh: Duration::from_secs(1) / self.rate.max(1),
        };
        let refused = |why| io::Error::other(format!("no clip can be made: {why:?}"));
        let (rate, heard) = self.heard(&samples, track.refresh);
        let sounds: Vec<_> = { heard.iter() }
            .map(|h| Sound {
                name: &h.name,
                rate,
                frames: h.frames.len() as u32,
            })
            .collect();
        let head = mp4::head(&track, &samples, &sounds).map_err(refused)?;
        let mut out = BufWriter::new(file);
        out.write_all(&head)?;
        for part in pictures.flat_map(|p| p.parts) {
            out.write_all(part)?;
        }
        for [left, right] in heard.iter().flat_map(|h| &h.frames) {
            let ([a, b], [c, d]) = (left.to_le_bytes(), right.to_le_bytes());
            out.write_all(&[a, b, c, d])?;
        }
        out.flush()
    }

    /// What was to be heard while the pictures were seen.
    fn heard(&self, samples: &[Sample], refresh: Duration) -> (u32, Vec<Heard>) {
        let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
            return (0, Vec::new());
        };
        let length = last.at.saturating_sub(first.at) + refresh;
        let cut = self.hearing.map(|h| h.cut(first.at, length));
        cut.unwrap_or_default()
    }
}

/// A path in `folder` for what is saved now, that nothing has yet; `kind` is
/// what its name ends with.
pub fn free(folder: &Path, title: &str, date: &Date, kind: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = name(title, date);
    let paths = (1..=MOST).map(|number| match number {
        1 => folder.join(format!("{name}.{kind}")),
        _ => folder.join(format!("{name} {number}.{kind}")),
    });
    let mut paths = paths.filter(|p| !p.exists() && !p.with_extension(GROWING).exists());
    paths.next().ok_or(io::ErrorKind::AlreadyExists.into())
}

/// Saves `clip` of the game `title` in `folder`, over nothing that is there.
pub fn save(folder: &Path, title: &str, date: &Date, clip: &Clip<'_>) -> io::Result<PathBuf> {
    let path = free(folder, title, date, "mp4")?;
    whole(path, |file| clip.write(file))
}

/// The file at `path` as `write` makes it: it has its name only once it is
/// whole.
pub fn whole(path: PathBuf, write: impl FnOnce(&File) -> io::Result<()>) -> io::Result<PathBuf> {
    let part = path.with_extension("part");
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&part)?;
    let written = write(&file).and_then(|()| fs::rename(&part, &path));
    if let Err(error) = written {
        // Half a clip is none.
        let _ = fs::remove_file(&part);
        return Err(error);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    const DATE: Date = Date {
        year: 2026,
        month: 12,
        day: 24,
        hour: 9,
        minute: 5,
        second: 7,
    };

    fn parameters() -> Parameters {
        Parameters {
            sequence: vec![0x67, 100, 0, 51, 1],
            picture: vec![0x68, 1],
        }
    }

    fn clip<'a>(ring: &'a Ring, parameters: &'a Parameters) -> Clip<'a> {
        Clip {
            ring,
            length: Duration::from_secs(30),
            size: (2560, 1600),
            parameters,
            rate: 60,
            hearing: None,
        }
    }

    #[test]
    fn accepts_two_clips_in_one_second_and_leaves_no_parts() {
        let dir = Scratch::beside_the_tests("clips");
        let mut ring = Ring::new(100, 4);
        ring.push(b"picture", true, Duration::from_secs(5));
        let parameters = parameters();
        let clip = clip(&ring, &parameters);
        let folder = dir.join("Clips");
        let first = save(&folder, "Over/watch  2", &DATE, &clip).unwrap();
        let second = save(&folder, "Over/watch  2", &DATE, &clip).unwrap();
        let named = |p: &Path| p.file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(named(&first), "Overwatch 2 2026-12-24 09-05-07.mp4");
        assert_eq!(named(&second), "Overwatch 2 2026-12-24 09-05-07 2.mp4");
        assert!(fs::read(&first).unwrap().ends_with(b"picture"));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
    }

    #[test]
    fn rejects_a_clip_of_nothing_and_leaves_nothing() {
        let dir = Scratch::beside_the_tests("clips-none");
        let (ring, parameters) = (Ring::new(100, 4), parameters());
        let clip = clip(&ring, &parameters);
        assert!(save(&dir.join("Clips"), "x", &DATE, &clip).is_err());
        assert_eq!(fs::read_dir(dir.join("Clips")).unwrap().count(), 0);
    }

    #[test]
    fn a_title_leads_nowhere_else_and_is_never_nothing() {
        assert_eq!(plain("../../etc/x\0y"), "etcxy");
        assert_eq!(plain("™ .. "), "Game");
        assert_eq!(plain(&"ö".repeat(200)).chars().count(), LONGEST);
    }
}
