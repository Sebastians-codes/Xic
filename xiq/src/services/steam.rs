//! The games Steam has here, from the files it keeps of each: for its menu
//! while it does not run, and so has none in the tray.
//!
//! Its libraries may be on drives that have to wake first: not for the main
//! thread.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: u32,
    pub name: String,
}

impl Game {
    /// What Steam is started with to start it.
    pub fn url(&self) -> String {
        format!("steam://rungameid/{}", self.id)
    }
}

const FLATPAK: &str = "com.valvesoftware.steam";

/// Whether an app is Steam, by its desktop id.
pub fn is_steam(id: &str) -> bool {
    let id = id.trim_end_matches(".desktop").to_lowercase();
    ["steam", "steam-native", "steam-runtime", FLATPAK].contains(&id.as_str())
}

/// Where the Steam with that desktop id has its files.
fn root(id: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let flatpak = id.trim_end_matches(".desktop").eq_ignore_ascii_case(FLATPAK);
    let places: &[&str] = if flatpak {
        &[".var/app/com.valvesoftware.Steam/.local/share/Steam", ".var/app/com.valvesoftware.Steam/data/Steam"]
    } else {
        &[".local/share/Steam", ".steam/steam", ".steam/root"]
    };
    places.iter().map(|p| home.join(p)).find(|p| p.join("steamapps").is_dir())
}

/// The games that Steam has here and that were played, the last one first.
pub fn last_played(id: &str, most: usize) -> Vec<Game> {
    root(id).map(|r| played_in(&r, most)).unwrap_or_default()
}

fn played_in(root: &Path, most: usize) -> Vec<Game> {
    let listed = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let mut libraries = vec![root.to_path_buf()];
    for path in values(&listed, "path").map(PathBuf::from) {
        if !libraries.contains(&path) {
            libraries.push(path);
        }
    }
    let mut games: Vec<(u64, Game)> = Vec::new();
    for file in libraries.iter().filter_map(|l| std::fs::read_dir(l.join("steamapps")).ok()).flatten().flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            continue;
        }
        let Some((at, game)) = std::fs::read_to_string(file.path()).ok().and_then(|text| read(&text)) else { continue };
        // (One library may be listed by two paths.)
        if !games.iter().any(|(_, g)| g.id == game.id) {
            games.push((at, game));
        }
    }
    games.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    games.into_iter().map(|(_, g)| g).take(most).collect()
}

/// It is all here, and not only being downloaded.
const INSTALLED: u32 = 4;

/// A game's file: when it was played last (what never was is a tool of Steam's,
/// or not of interest), and the game.
fn read(text: &str) -> Option<(u64, Game)> {
    let one = |key: &str| values(text, key).next();
    let at = one("LastPlayed")?.parse().ok().filter(|at| *at > 0)?;
    let state: u32 = one("StateFlags")?.parse().ok()?;
    let name = one("name").filter(|n| !n.is_empty())?;
    (state & INSTALLED != 0).then_some((at, Game { id: one("appid")?.parse().ok()?, name }))
}

/// The values of a key in Valve's format, wherever they are in it: a line for
/// each, `"key" "value"`.
fn values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = String> + 'a {
    text.lines().filter_map(move |line| {
        let rest = line.trim().strip_prefix('"')?;
        let (found, rest) = rest.split_once('"')?;
        let value = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
        found.eq_ignore_ascii_case(key).then(|| value.replace("\\\"", "\"").replace("\\\\", "\\"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: u32, name: &str, state: u32, played: u64) -> String {
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{state}\"\n\t\"LastPlayed\"\t\t\"{played}\"\n\t\"UserConfig\"\n\t{{\n\t\t\"language\"\t\t\"english\"\n\t}}\n}}\n")
    }

    /// A directory that goes with the test.
    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("xiq-steam-{}-{:?}", std::process::id(), std::thread::current().id()));
            std::fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_game_is_read_and_what_was_never_played_or_is_not_there_is_not() {
        assert_eq!(read(&manifest(1898300, "ASKA", 4, 1797991077)), Some((1797991077, Game { id: 1898300, name: "ASKA".into() })));
        assert_eq!(read(&manifest(7, "A \\\"good\\\" one", 6, 5)).unwrap().1.name, "A \"good\" one");
        for none in [manifest(1493710, "Proton Experimental", 4, 0), manifest(5, "Half there", 1026, 9), "no such thing".into(), String::new()] {
            assert_eq!(read(&none), None, "{none}");
        }
    }

    #[test]
    fn the_last_played_of_all_libraries_come_first() {
        let dir = Dir::new();
        let (home, other) = (dir.0.join("Steam"), dir.0.join("games"));
        for (library, id, name, played) in [(&home, 1, "Old", 10), (&other, 2, "New", 30), (&home, 3, "Between", 20), (&home, 4, "Never", 0)] {
            std::fs::create_dir_all(library.join("steamapps")).unwrap();
            std::fs::write(library.join(format!("steamapps/appmanifest_{id}.acf")), manifest(id, name, 4, played)).unwrap();
        }
        let listed = format!("\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"2\"\n\t{{\n\t\t\"path\"\t\t\"/not/there\"\n\t}}\n}}\n", home.display(), other.display());
        std::fs::write(home.join("steamapps/libraryfolders.vdf"), listed).unwrap();
        let names = |most| played_in(&home, most).into_iter().map(|g| g.name).collect::<Vec<_>>();
        assert_eq!(names(9), ["New", "Between", "Old"]);
        assert_eq!(names(2), ["New", "Between"]);
        assert_eq!(played_in(&home, 1)[0].url(), "steam://rungameid/2");
    }

    #[test]
    fn steam_is_known_by_its_desktop_id_and_no_other_app_is() {
        assert!(["steam.desktop", "com.valvesoftware.Steam.desktop", "steam-native.desktop"].into_iter().all(is_steam));
        assert!(!["steamtinkerlaunch.desktop", "Overwatch.desktop", ""].into_iter().any(is_steam));
    }
}
