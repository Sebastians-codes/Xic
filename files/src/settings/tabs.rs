//! The tabs a window had last, for the next to begin with. A file of its own: nobody writes it
//! by hand.

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use super::file::{text, write};
use super::folders::{escape, unescape};

const NAME: &str = "tabs";

/// A tab: the folder in use and, where two show, the other one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptTab {
    pub path: PathBuf,
    pub other: Option<PathBuf>,
    /// The folder in use is the right one of two.
    pub right: bool,
}

impl KeptTab {
    pub fn on(path: PathBuf) -> KeptTab {
        KeptTab { path, other: None, right: false }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tabs {
    pub tabs: Vec<KeptTab>,
    pub current: usize,
}

impl Tabs {
    /// What can't be read is taken for nothing.
    pub fn load(folder: &Path) -> Tabs {
        let text = text(folder, NAME).unwrap_or_default();
        let mut kept = Tabs::default();
        for line in text.split(|&b| b == b'\n') {
            let Some(at) = line.iter().position(|&b| b == b' ') else { continue };
            let path = PathBuf::from(OsString::from_vec(unescape(&line[at + 1..])));
            if !path.is_absolute() {
                continue;
            }
            match (&line[..at], kept.tabs.last_mut()) {
                (b"tab", _) => kept.tabs.push(KeptTab::on(path)),
                (b"current", _) => {
                    kept.current = kept.tabs.len();
                    kept.tabs.push(KeptTab::on(path));
                }
                (side @ (b"left" | b"right"), Some(tab)) => {
                    (tab.other, tab.right) = (Some(path), side == b"left");
                }
                _ => {}
            }
        }
        kept
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        let mut out = Vec::new();
        let mut line = |word: &str, path: &Path| {
            out.extend_from_slice(word.as_bytes());
            out.push(b' ');
            escape(path.as_os_str().as_bytes(), &mut out);
            out.push(b'\n');
        };
        for (at, tab) in self.tabs.iter().enumerate() {
            line(if at == self.current { "current" } else { "tab" }, &tab.path);
            if let Some(other) = &tab.other {
                line(if tab.right { "left" } else { "right" }, other);
            }
        }
        write(folder, NAME, &out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_come_back_as_they_were_also_with_odd_names() {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/kept-tabs");
        let _ = std::fs::remove_dir_all(&at);
        let odd = PathBuf::from(OsString::from_vec(b"/a \\n\n\xff".to_vec()));
        let two = |right| KeptTab { path: odd.clone(), other: Some("/b c".into()), right };
        let tabs = Tabs { tabs: vec![KeptTab::on("/".into()), two(true), two(false)], current: 1 };
        assert_eq!(Tabs::load(&at), Tabs::default());
        tabs.save(&at).unwrap();
        assert_eq!(Tabs::load(&at), tabs);
        std::fs::write(at.join(NAME), "right /x\ntab x\nnonsense\ncurrent /y").unwrap();
        assert_eq!(Tabs::load(&at), Tabs { tabs: vec![KeptTab::on("/y".into())], current: 0 });
    }
}
