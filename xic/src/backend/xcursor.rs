//! Cursor themes on disk: where they are looked for, and a cursor's file by
//! its name, through the themes a theme inherits.

use std::fs;
use std::path::{Path, PathBuf};

/// Themes followed one into the next before giving up.
const DEEPEST: usize = 8;
/// A larger file is no cursor's.
const MOST_BYTES: u64 = 16 << 20;

#[derive(Debug, Clone, Default)]
pub struct Themes {
    /// Folders that hold themes, the first that has one first.
    pub folders: Vec<PathBuf>,
    pub name: String,
}

impl Themes {
    /// As libXcursor looks: in `path` (`XCURSOR_PATH`), else the usual
    /// folders under `home` and the system's; the theme `name`, else
    /// `default`.
    pub fn new(name: Option<&str>, path: Option<&str>, home: Option<&Path>) -> Self {
        let folders = match path {
            Some(path) => path.split(':').map(PathBuf::from).collect(),
            None => {
                let own = home
                    .into_iter()
                    .flat_map(|h| [h.join(".local/share/icons"), h.join(".icons")]);
                let system = ["/usr/share/icons", "/usr/share/pixmaps"];
                own.chain(system.map(PathBuf::from)).collect()
            }
        };
        let name = name.filter(|n| !n.is_empty()).unwrap_or("default");
        Themes {
            folders,
            name: name.to_owned(),
        }
    }

    /// The file of the cursor called `cursor`.
    pub fn read(&self, cursor: &str) -> Option<Vec<u8>> {
        self.find(&self.name, cursor, &mut Vec::new())
    }

    fn find(&self, theme: &str, cursor: &str, seen: &mut Vec<String>) -> Option<Vec<u8>> {
        if seen.len() >= DEEPEST || seen.iter().any(|s| s == theme) {
            return None;
        }
        seen.push(theme.to_owned());
        let folders = || self.folders.iter().map(|f| f.join(theme));
        let found = folders().find_map(|t| small(&t.join("cursors").join(cursor)));
        if found.is_some() {
            return found;
        }
        let index = folders().find_map(|t| fs::read_to_string(t.join("index.theme")).ok())?;
        inherited(&index).find_map(|parent| self.find(parent, cursor, seen))
    }
}

fn small(path: &Path) -> Option<Vec<u8>> {
    let size = fs::metadata(path).ok().filter(|m| m.is_file())?.len();
    (size <= MOST_BYTES).then(|| fs::read(path).ok())?
}

/// The themes an `index.theme` says it inherits.
fn inherited(index: &str) -> impl Iterator<Item = &str> {
    let line = index.lines().find_map(|l| {
        let (key, value) = l.split_once('=')?;
        (key.trim() == "Inherits").then_some(value)
    });
    let names = line.into_iter().flat_map(|v| v.split([',', ';', ':']));
    names.map(str::trim).filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    fn put(folder: &Path, file: &str, content: &str) {
        let path = folder.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn a_cursor_is_found_in_the_theme_or_in_what_it_inherits() {
        let icons = Scratch::beside_the_tests("themes");
        put(&icons, "mine/cursors/text", "mine");
        put(
            &icons,
            "mine/index.theme",
            "[Icon Theme]\nInherits = base, other\n",
        );
        put(&icons, "other/cursors/default", "other");
        // One that inherits itself ends.
        put(&icons, "base/index.theme", "Inherits=mine");
        let themes = Themes::new(Some("mine"), icons.to_str(), None);
        assert_eq!(themes.read("text"), Some(b"mine".to_vec()));
        assert_eq!(themes.read("default"), Some(b"other".to_vec()));
        assert_eq!(themes.read("grab"), None);
    }

    #[test]
    fn without_a_name_or_path_the_default_theme_in_the_usual_folders() {
        let themes = Themes::new(None, None, Some(Path::new("/home/x")));
        assert_eq!(themes.name, "default");
        assert_eq!(themes.folders[0], Path::new("/home/x/.local/share/icons"));
        assert!(themes.folders.contains(&PathBuf::from("/usr/share/icons")));
    }
}
