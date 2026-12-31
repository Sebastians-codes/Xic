//! The settings' file: `name = value` lines, `#` for comments.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::{OPTIONS, Settings};

const NAME: &str = "settings";
/// Far past what anybody writes by hand.
const MOST: u64 = 1 << 20;
const KEY: &str = "key.";

/// The settings as read, and what was wrong with the file, a line each. Nothing wrong with it
/// stops the start.
#[derive(Debug, Default)]
pub struct Loaded {
    pub settings: Settings,
    pub problems: Vec<String>,
}

/// The text of the file `name` in `folder`. A pipe or an endless file is not read.
pub(super) fn text(folder: &Path, name: &str) -> io::Result<Vec<u8>> {
    let path = folder.join(name);
    let meta = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    if !meta.is_file() || meta.len() > MOST {
        return Err(io::Error::other("not a file of settings"));
    }
    let mut text = Vec::new();
    File::open(path)?.take(MOST).read_to_end(&mut text)?;
    Ok(text)
}

/// Writes the file whole or not at all. One that is a link stays one: its target is written.
pub(super) fn write(folder: &Path, name: &str, text: &[u8]) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let path = folder.join(name);
    let path = fs::canonicalize(&path).unwrap_or(path);
    let mut part = path.clone().into_os_string();
    part.push(format!(".{}.part", std::process::id()));
    let part = PathBuf::from(part);
    let written = File::create(&part)
        .and_then(|mut file| file.write_all(text).and_then(|()| file.sync_data()))
        .and_then(|()| fs::rename(&part, &path));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

/// `name` and `value` of a line that sets something.
fn parts(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    Some((name.trim(), value.trim()))
}

fn apply(settings: &mut Settings, name: &str, value: &str) -> Result<(), String> {
    if let Some(command) = name.strip_prefix(KEY) {
        settings.bound.insert(command.to_owned(), value.to_owned());
        return Ok(());
    }
    let setting = OPTIONS
        .iter()
        .find(|setting| setting.name == name)
        .ok_or_else(|| format!("there is no setting “{name}”"))?;
    if (setting.set)(settings, value) {
        Ok(())
    } else {
        Err(format!("“{name}” can't be “{value}”"))
    }
}

impl Settings {
    /// Reads them from the config folder `folder`.
    pub fn load(folder: &Path) -> Loaded {
        let mut loaded = Loaded::default();
        let text = match text(folder, NAME) {
            Ok(text) => text,
            Err(error) => {
                loaded.problems.push(format!("the settings can't be read: {error}"));
                return loaded;
            }
        };
        for (number, line) in String::from_utf8_lossy(&text).lines().enumerate() {
            let plain = line.trim();
            if plain.is_empty() || plain.starts_with('#') {
                continue;
            }
            let applied = match parts(line) {
                Some((name, value)) => apply(&mut loaded.settings, name, value),
                None => Err("this is no “name = value”".to_owned()),
            };
            if let Err(problem) = applied {
                loaded.problems.push(format!("line {}: {problem}", number + 1));
            }
        }
        loaded
    }

    /// Whether a line of the file gives `value` back as it is.
    pub fn can_hold(value: &str) -> bool {
        value.trim() == value && !value.contains(['\n', '\r'])
    }

    /// Writes what differs from the file into it, and leaves the rest of it as it is.
    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let before = text(folder, NAME)?;
        // kept byte for byte, so that a line in another encoding survives
        let mut lines: Vec<Vec<u8>> = before.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect();
        if lines.last().is_some_and(Vec::is_empty) {
            lines.pop();
        }
        let mut wanted: Vec<(String, String)> =
            OPTIONS.iter().map(|setting| (setting.name.to_owned(), (setting.get)(self))).collect();
        wanted.extend(self.bound.iter().map(|(name, key)| (format!("{KEY}{name}"), key.clone())));
        let mut written = vec![false; wanted.len()];
        let mut dropped = vec![false; lines.len()];
        // backwards: of two lines for one name the last one counts
        for (at, line) in lines.iter_mut().enumerate().rev() {
            let text = String::from_utf8_lossy(line);
            let Some((name, value)) = parts(&text) else { continue };
            let Some(found) = wanted.iter().position(|(wanted, _)| wanted == name) else {
                // a key given back
                dropped[at] = name.starts_with(KEY);
                continue;
            };
            let new = &wanted[found].1;
            let mut read = Settings::default();
            // a value that can't be read sets nothing: the line is its writer's to mend
            if apply(&mut read, name, value).is_err() {
                continue;
            }
            let same = match name.strip_prefix(KEY) {
                Some(_) => value == new,
                None => OPTIONS.iter().any(|s| s.name == name && (s.get)(&read) == *new),
            };
            // a line break would make two lines of it
            if !written[found] && !same && !new.contains(['\n', '\r']) {
                *line = format!("{name} = {new}").into_bytes();
            }
            written[found] = true;
        }
        let mut out = Vec::new();
        for (line, _) in lines.iter().zip(dropped).filter(|(_, dropped)| !dropped) {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
        let default = Settings::default();
        for ((name, value), written) in wanted.iter().zip(written) {
            let usual = OPTIONS.iter().any(|s| s.name == name && (s.get)(&default) == *value);
            if !written && !usual && !value.contains(['\n', '\r']) {
                out.extend_from_slice(format!("{name} = {value}\n").as_bytes());
            }
        }
        if out == before { Ok(()) } else { write(folder, NAME, &out) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_with_a_line_break_never_makes_two_lines() {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/line-break");
        for before in ["", "start-folder = ~/box\n"] {
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join(NAME), before).unwrap();
            let mut settings = Settings::load(&at).settings;
            settings.start_folder = "~/two\nhidden = on".to_owned();
            settings.save(&at).unwrap();
            assert_eq!(std::fs::read_to_string(at.join(NAME)).unwrap(), before);
        }
    }
}
