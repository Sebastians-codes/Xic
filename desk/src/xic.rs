//! Asking the xic one runs in something, over its control socket: a line there, an answer back.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Longer than xic takes to answer.
const PATIENCE: Duration = Duration::from_secs(1);
/// Bytes of an answer that are read: none of them is as long.
const MOST: u64 = 1 << 18;

/// Its socket, as `variable` answers for the environment.
pub fn socket(variable: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let set = |name| variable(name).filter(|value| !value.is_empty());
    if let Some(socket) = set("XIC_SOCKET") {
        return Some(socket.into());
    }
    let (folder, display) = (set("XDG_RUNTIME_DIR")?, set("WAYLAND_DISPLAY")?);
    Some(Path::new(&folder).join(format!("xic-{display}.sock")))
}

/// What it answers. An error is that nobody does; `None` that this xic does not know of it.
pub fn ask(socket: &Path, what: &str) -> io::Result<Option<String>> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    stream.write_all(format!("{what}\n").as_bytes())?;
    let mut answer = String::new();
    stream.take(MOST).read_to_string(&mut answer)?;
    let told = answer.split_once('\n').filter(|(first, _)| first.starts_with("ok "));
    Ok(told.map(|(_, answer)| answer.to_owned()))
}

/// A text as Rust writes it between quotes, and what follows it.
pub fn quoted(text: &str) -> Option<(String, &str)> {
    let mut inside = String::new();
    let mut letters = text.strip_prefix('"')?.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some((inside, &text[at + 2..])),
            '\\' => match letters.next()?.1 {
                'u' => {
                    let code: String =
                        letters.by_ref().map(|(_, c)| c).take_while(|c| *c != '}').collect();
                    let code = u32::from_str_radix(code.strip_prefix('{')?, 16).ok()?;
                    inside.push(char::from_u32(code)?);
                }
                'n' | 'r' | 't' | '0' => inside.push(' '),
                other => inside.push(other),
            },
            other => inside.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_is_the_one_named_else_that_of_the_display() {
        let of = |set: &'static [(&str, &str)]| {
            socket(|name| set.iter().find(|(key, _)| *key == name).map(|(_, v)| (*v).to_owned()))
        };
        let display = [("XDG_RUNTIME_DIR", "/run/me"), ("WAYLAND_DISPLAY", "wayland-1")];
        assert_eq!(of(&[("XIC_SOCKET", "/a/b.sock")]), Some("/a/b.sock".into()));
        let found = socket(|name| {
            display.iter().find(|(key, _)| *key == name).map(|(_, v)| (*v).to_owned())
        });
        assert_eq!(found, Some("/run/me/xic-wayland-1.sock".into()));
        assert_eq!(of(&[("XIC_SOCKET", ""), ("XDG_RUNTIME_DIR", "/run/me")]), None);
    }
}
