//! How a picture gets on the clipboard, and how one of xic's copies is had.

use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use desk::copies::{self, Ask, Told};

use crate::open;
use crate::pixels::Pixels;

/// Puts a PNG on the clipboard, or says why not.
pub type Way = Arc<dyn Fn(Vec<u8>) -> Result<(), String> + Send + Sync>;

fn socket() -> Option<PathBuf> {
    copies::socket(|name| std::env::var(name).ok())
}

/// xic keeps it, so that it is there once this is closed. On another desktop, or where xic does not
/// know this program for its own, `wl-copy` does.
pub fn copy(png: Vec<u8>) -> Result<(), String> {
    if socket().is_some_and(|socket| keep(&socket, &png).is_ok()) {
        return Ok(());
    }
    hand(&png).map_err(|why| match why.kind() {
        io::ErrorKind::NotFound => "xic does not take it, and there is no wl-copy".to_owned(),
        _ => format!("wl-copy: {why}"),
    })
}

fn keep(socket: &Path, png: &[u8]) -> io::Result<()> {
    let (mut asker, mut teller) = copies::connect(socket)?;
    asker.ask(&Ask::PutPicture(png.to_vec()))?;
    while !matches!(teller.hear()?, Told::Taken(_)) {}
    Ok(())
}

fn hand(png: &[u8]) -> io::Result<()> {
    let mut copy = Command::new("wl-copy");
    copy.args(["--type", "image/png"]).stdin(Stdio::piped());
    let mut copy = copy.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    if let Some(mut input) = copy.stdin.take() {
        input.write_all(png)?;
    }
    let done = copy.wait()?;
    if done.success() { Ok(()) } else { Err(io::Error::other(done.to_string())) }
}

/// The picture that is on the clipboard, or why there is none.
pub type From = Arc<dyn Fn() -> Result<Pixels, String> + Send + Sync>;

/// One that was copied as such, or the file of one.
pub fn pasted() -> Result<Pixels, String> {
    let of = |kind: &str| {
        let asked = Command::new("wl-paste").args(["--no-newline", "--type", kind]).output();
        match asked {
            Ok(done) if done.status.success() => Ok(Some(done.stdout)),
            Ok(_) => Ok(None),
            Err(_) => Err("There is no wl-paste to take it from the clipboard".to_owned()),
        }
    };
    if let Some(png) = of("image/png")? {
        return Pixels::of_png(png).ok_or_else(|| "The copied picture is damaged".into());
    }
    let list = of("text/uri-list")?.unwrap_or_default();
    let path =
        file(&String::from_utf8_lossy(&list)).ok_or("There is no picture on the clipboard")?;
    open::picture(&path)
}

/// The first file of a list of addresses, with what is written in it as %20 and the like.
fn file(list: &str) -> Option<PathBuf> {
    let address = list.lines().find_map(|line| line.trim().strip_prefix("file://"))?;
    let mut bytes = Vec::new();
    let mut rest = address.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = match (first, tail) {
            (b'%', [a, b, ..]) => {
                let code = [*a, *b];
                std::str::from_utf8(&code).ok().and_then(|code| u8::from_str_radix(code, 16).ok())
            }
            _ => None,
        };
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

/// The bytes of one of xic's copies.
pub fn copied(id: u64) -> Result<Vec<u8>, String> {
    let gone = |why: io::Error| format!("xic did not hand it over ({why})");
    let socket = socket().ok_or("there is no xic here")?;
    let (mut asker, mut teller) = copies::connect(&socket).map_err(gone)?;
    asker.ask(&Ask::Whole(id)).map_err(gone)?;
    loop {
        match teller.hear().map_err(gone)? {
            Told::Whole(which, bytes) if which == id => return Ok(bytes),
            Told::Lost(which) if which == id => return Err("xic has it no more".into()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_file_is_found_by_its_address() {
        let list = "copy\r\nfile:///home/me/two%20words/100%25.png\r\nfile:///other\r\n";
        assert_eq!(file(list), Some("/home/me/two words/100%.png".into()));
        assert_eq!(file("https://example.org/a.png"), None);
    }
}
