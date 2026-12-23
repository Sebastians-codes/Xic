//! A still picture being taken: the user points if need be (`slurp`), and
//! `grim` captures, into a file only the user can read or, for a colour, to
//! us. Both are programs of their own that are waited for in the loop.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::desk::{Response, Taken, Want};
use super::tools;
use crate::backend::child::Child;
use crate::backend::cpu_time::monotonic;
use crate::backend::poll::PollSet;
use crate::config::{CAPTURER, POINTER_AREA, POINTER_POINT};

/// The most of a one-pixel picture that is read.
const LONGEST_PIXEL: u64 = 256;

/// A picture's file, removed again unless it is finished.
struct Picture {
    path: PathBuf,
    done: bool,
}

impl Drop for Picture {
    fn drop(&mut self) {
        if !self.done {
            // It holds nothing anyone waits for.
            let _ = fs::remove_file(&self.path);
        }
    }
}

enum Stage {
    Pointing(Child, UnixStream),
    Picture(Child, Picture),
    Pixel(Child, UnixStream),
}

pub struct Shot {
    pub number: u64,
    want: Want,
    stage: Stage,
    folder: PathBuf,
}

impl Picture {
    /// A new file in `folder` that is nobody else's, not even through a link
    /// someone laid there.
    fn new(folder: &Path, number: u64) -> io::Result<(Self, File)> {
        let time = monotonic().as_nanos();
        let id = std::process::id();
        let path = folder.join(format!("screenshot-{id}-{number}-{time}.png"));
        let options = &mut OpenOptions::new();
        let file = options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        Ok((Picture { path, done: false }, file))
    }
}

/// `path` as a URI.
fn uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(char::from(byte));
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

/// The colour of a picture of one pixel in the binary PPM format.
fn colour(ppm: &[u8]) -> Option<[f64; 3]> {
    let mut parts = ppm.splitn(5, u8::is_ascii_whitespace);
    let mut next = || parts.next();
    let head = [next()?, next()?, next()?, next()?];
    if head != [b"P6".as_slice(), b"1", b"1", b"255"] {
        return None;
    }
    let pixel: [u8; 3] = next()?.try_into().ok()?;
    Some(pixel.map(|part| f64::from(part) / 255.0))
}

/// Captures into `out`, what `more` says.
fn capture(more: &[&str], out: OwnedFd) -> io::Result<Child> {
    let mut command = Command::new(CAPTURER);
    command.args(more).arg("-").stdin(Stdio::null());
    command.stdout(Stdio::from(out));
    Child::spawn(command)
}

impl Shot {
    /// Pictures go into `folder`.
    pub fn new(number: u64, want: Want, folder: PathBuf) -> io::Result<Self> {
        let stage = match want {
            Want::Screen => picture(&folder, number, &[])?,
            Want::Area => pointing(&POINTER_AREA)?,
            Want::Colour => pointing(&POINTER_POINT)?,
        };
        Ok(Shot {
            number,
            want,
            stage,
            folder,
        })
    }

    pub fn watch(&self, polled: &mut PollSet) {
        let (Stage::Pointing(child, _) | Stage::Picture(child, _) | Stage::Pixel(child, _)) =
            &self.stage;
        polled.watch(child.as_fd(), false);
    }

    /// Goes on once a program has ended.
    pub fn turn(mut self) -> io::Result<Turned> {
        let (Stage::Pointing(child, _) | Stage::Picture(child, _) | Stage::Pixel(child, _)) =
            &mut self.stage;
        if !child.has_ended() {
            return Ok(Turned::On(self));
        }
        let failed = |what: &str| Err(io::Error::other(format!("{what} failed")));
        self.stage = match self.stage {
            Stage::Pointing(child, answer) => {
                let place = tools::answer(answer, tools::LONGEST)?;
                let place = String::from_utf8_lossy(&place);
                let place = place.trim();
                if !child.reap()?.success() || place.is_empty() {
                    return Ok(Turned::Over(Err(Response::Cancelled)));
                }
                match self.want {
                    Want::Colour => {
                        let (ours, theirs) = UnixStream::pair()?;
                        let more = ["-s", "1", "-t", "ppm", "-g", place];
                        Stage::Pixel(capture(&more, theirs.into())?, ours)
                    }
                    _ => picture(&self.folder, self.number, &["-g", place])?,
                }
            }
            Stage::Picture(child, mut picture) => {
                if !child.reap()?.success() {
                    return failed("taking a screenshot");
                }
                picture.done = true;
                let taken = Taken::Picture(uri(&picture.path));
                return Ok(Turned::Over(Ok(taken)));
            }
            Stage::Pixel(child, answer) => {
                let pixel = tools::answer(answer, LONGEST_PIXEL)?;
                return match colour(&pixel).filter(|_| child.reap().is_ok_and(|s| s.success())) {
                    Some(colour) => Ok(Turned::Over(Ok(Taken::Colour(colour)))),
                    None => failed("reading a colour"),
                };
            }
        };
        Ok(Turned::On(self))
    }
}

pub enum Turned {
    On(Shot),
    Over(Result<Taken, Response>),
}

fn pointing(argv: &[&str]) -> io::Result<Stage> {
    let (child, answer) = tools::ask(argv)?;
    Ok(Stage::Pointing(child, answer))
}

fn picture(folder: &Path, number: u64, more: &[&str]) -> io::Result<Stage> {
    let (picture, file) = Picture::new(folder, number)?;
    Ok(Stage::Picture(capture(more, file.into())?, picture))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::*;
    use crate::scratch::Scratch;

    #[test]
    fn a_picture_s_file_is_the_user_s_alone_and_goes_unless_finished() {
        let dir = Scratch::beside_the_tests("shot");
        let (mut kept, _) = Picture::new(&dir, 1).unwrap();
        let (dropped, _) = Picture::new(&dir, 2).unwrap();
        assert_eq!(fs::metadata(&kept.path).unwrap().mode() & 0o777, 0o600);
        let (there, gone) = (kept.path.clone(), dropped.path.clone());
        kept.done = true;
        drop((kept, dropped));
        assert!(there.exists() && !gone.exists());
    }

    #[test]
    fn a_path_is_told_as_a_uri_whatever_is_in_it() {
        let path = Path::new("/tmp/a b/å%.png");
        assert_eq!(uri(path), "file:///tmp/a%20b/%C3%A5%25.png");
    }

    #[test]
    fn accepts_a_picture_of_one_pixel() {
        assert_eq!(colour(b"P6\n1 1\n255\n\xff\x00\x33"), Some([1.0, 0.0, 0.2]));
        // A colour may look like the space between the numbers.
        assert_eq!(
            colour(b"P6\n1 1\n255\n\x0a\x0a\x0a").map(|c| c[0] > 0.0),
            Some(true)
        );
    }

    #[test]
    fn rejects_other_pictures_and_none() {
        for wrong in [
            b"".as_slice(),
            b"P6\n1 1\n255\n\xff",
            b"P6\n2 1\n255\n\x01\x02\x03",
            b"P5\n1 1\n255\n\x01\x02\x03",
        ] {
            assert_eq!(colour(wrong), None, "{wrong:?}");
        }
    }
}
