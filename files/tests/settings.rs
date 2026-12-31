//! The settings and their file, each test in a folder of its own.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use files::read::Sort;
use files::settings::{Choice, FolderView, Folders, GridSize, OPTIONS, Settings, Values, View};

fn folder(name: &str) -> PathBuf {
    let at = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("settings-{name}"));
    let _ = fs::remove_dir_all(&at);
    fs::create_dir_all(&at).unwrap();
    at
}

fn read(at: &Path) -> String {
    fs::read_to_string(at.join("settings")).unwrap()
}

#[test]
fn every_setting_takes_each_of_its_values_and_gives_it_back() {
    for setting in OPTIONS {
        let mut settings = Settings::default();
        let words: Vec<String> = match (setting.values)() {
            Values::Switch => vec!["off".into(), "on".into()],
            Values::Choice(all) => all.iter().map(|one| one.0.to_owned()).collect(),
            Values::Number => vec!["7".into()],
            Values::Text => vec!["a b=c".into()],
        };
        for word in words {
            assert!((setting.set)(&mut settings, &word), "{} {word}", setting.name);
            assert_eq!((setting.get)(&settings), word, "{}", setting.name);
        }
        setting.reset(&mut settings);
        assert_eq!(settings, Settings::default(), "{}", setting.name);
    }
}

#[test]
fn wrong_lines_are_said_and_stop_nothing() {
    let at = folder("wrong");
    let text = "view = grid\nwobble = 1\nrows = huge\nnonsense\n# view = tree\nkey.rename = f9\n";
    fs::write(at.join("settings"), text).unwrap();
    let loaded = Settings::load(&at);
    assert_eq!(loaded.settings.view, View::Grid);
    assert_eq!(loaded.settings.bound["rename"], "f9");
    let lines: Vec<_> = loaded.problems.iter().map(|p| &p[..6]).collect();
    assert_eq!(lines, ["line 2", "line 3", "line 4"]);
}

#[test]
fn saving_keeps_what_was_written_by_hand() {
    let at = folder("hand");
    let mine = b"# mine \xff\nhidden=yes\nwobble = 1\nview = grid\nkey.old = x\n";
    fs::write(at.join("settings"), mine).unwrap();
    let mut settings = Settings::load(&at).settings;
    settings.save(&at).unwrap();
    assert_eq!(fs::read(at.join("settings")).unwrap(), mine);
    settings.view = View::Tree;
    settings.dates = files::settings::Dates::Ago;
    settings.bound.remove("old");
    settings.bound.insert("new".into(), "y".into());
    settings.save(&at).unwrap();
    let written = fs::read(at.join("settings")).unwrap();
    assert_eq!(
        written,
        b"# mine \xff\nhidden=yes\nwobble = 1\nview = tree\ndates = ago\nkey.new = y\n"
    );
    assert_eq!(Settings::load(&at).settings, settings);
    // back to the default: the line says so
    settings.view = View::Details;
    settings.save(&at).unwrap();
    assert!(read_lossy(&at).contains("view = details\n"));
}

#[test]
fn a_mistyped_line_is_left_for_its_writer_to_mend() {
    let at = folder("mistyped");
    fs::write(at.join("settings"), "rows = rmy\nview = gird\n").unwrap();
    let mut settings = Settings::load(&at).settings;
    settings.save(&at).unwrap();
    assert_eq!(read(&at), "rows = rmy\nview = gird\n");
    settings.view = View::Details;
    settings.save(&at).unwrap();
    assert_eq!(read(&at), "rows = rmy\nview = gird\nview = details\n");
    assert_eq!(Settings::load(&at).settings, settings);
}

fn read_lossy(at: &Path) -> String {
    String::from_utf8_lossy(&fs::read(at.join("settings")).unwrap()).into_owned()
}

#[test]
fn a_linked_file_stays_a_link_and_a_pipe_is_not_read() {
    let at = folder("link");
    fs::write(at.join("real"), "").unwrap();
    symlink(at.join("real"), at.join("settings")).unwrap();
    let settings = Settings { hidden: true, ..Settings::default() };
    settings.save(&at).unwrap();
    assert!(fs::symlink_metadata(at.join("settings")).unwrap().is_symlink());
    assert_eq!(read(&at), "hidden = on\n");

    let at = folder("pipe");
    rustix::fs::mkfifoat(rustix::fs::CWD, at.join("settings"), 0o600.into()).unwrap();
    assert_eq!(Settings::load(&at).problems.len(), 1);
}

#[test]
fn a_folder_keeps_its_own_view() {
    let at = folder("folders");
    let odd = Path::new(OsStr::from_bytes(b"/a b\n\\n\xff"));
    let mut settings = Settings::default();
    let mut folders = Folders::default();
    let grid = FolderView {
        view: View::Grid,
        grid_size: GridSize::Huge,
        sort: Sort::Size,
        descending: true,
    };
    assert!(!folders.set(odd, grid, &mut settings));
    folders.save(&at).unwrap();
    let mut folders = Folders::load(&at);
    assert_eq!(folders.view(odd, &settings), grid);
    assert_eq!(folders.view(Path::new("/other"), &settings), FolderView::of(&settings));

    settings.folder_views = false;
    assert_eq!(folders.view(odd, &settings), FolderView::of(&settings));
    assert!(folders.set(odd, grid, &mut settings));
    assert_eq!((settings.view, settings.sort), (View::Grid, Sort::Size));

    settings = Settings::default();
    folders.set(odd, grid, &mut settings);
    assert!(folders.use_for_all(grid, &mut settings));
    assert_eq!(folders, Folders::default());
    assert_eq!(Sort::from_word("modified"), Some(Sort::Modified));
}
