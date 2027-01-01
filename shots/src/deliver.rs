//! How a picture gets on the clipboard, and how one of xic's copies is had.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use desk::copies::{self, Ask, Told};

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
