use std::path::PathBuf;

use super::*;

/// An empty directory of this test's own.
fn directory(name: &str) -> PathBuf {
    let path = std::env::current_exe().unwrap().with_extension(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(path.join("src/deeper")).unwrap();
    std::fs::create_dir_all(path.join("target")).unwrap();
    path
}

fn watching(root: &Path) -> Watcher {
    let mut watcher = Watcher::new().unwrap();
    watcher.add_tree(root).unwrap();
    watcher
}

/// The longest a change that is there may take to be seen.
const LIMIT: Option<Duration> = Some(Duration::from_secs(2));

#[test]
fn accepts_sources_and_new_directories() {
    for name in ["main.rs", "wayland.xml", "Cargo.toml"] {
        assert!(relevant(name, false), "{name}");
    }
    assert!(relevant("handlers", true));
}

#[test]
fn rejects_other_files_hidden_ones_and_build_output() {
    for name in ["notes.md", "main.rs~", ".main.rs.swp", ".hidden.rs", "rs"] {
        assert!(!relevant(name, false), "{name}");
    }
    assert!(!relevant("target", true));
    assert!(!relevant(".git", true));
}

#[test]
fn a_changed_source_deep_down_is_seen() {
    let root = directory("watch-deep");
    let mut watcher = watching(&root);
    std::fs::write(root.join("src/deeper/a.rs"), "x").unwrap();
    assert!(watcher.wait(LIMIT).unwrap());
}

#[test]
fn what_cannot_change_the_build_is_not_reported() {
    let root = directory("watch-quiet");
    let mut watcher = watching(&root);
    std::fs::write(root.join("src/notes.md"), "x").unwrap();
    std::fs::write(root.join("target/built.rs"), "x").unwrap();
    assert!(!watcher.wait(Some(Duration::ZERO)).unwrap());
}

#[test]
fn cut_off_events_are_ignored() {
    assert!(!concerns(&[]));
    assert!(!concerns(&[1; 15]));
    let mut long = [0; HEAD];
    long[12..].copy_from_slice(&u32::MAX.to_ne_bytes());
    assert!(!concerns(&long));
}

/// Editors and tools make directories and remove them again at once.
#[test]
fn accepts_a_directory_that_vanished_while_walking() {
    let root = directory("watch-vanished");
    let mut watcher = Watcher::new().unwrap();
    watcher.add_below(&root.join("gone")).unwrap();
}

#[test]
fn rejects_a_tree_that_is_not_there() {
    let root = directory("watch-missing");
    let mut watcher = Watcher::new().unwrap();
    assert!(watcher.add_tree(&root.join("gone")).is_err());
}

#[test]
fn an_overflowed_queue_counts_as_a_change() {
    // `wd` -1, the overflow bit, no name.
    let mut event = [0; HEAD];
    event[..4].copy_from_slice(&(-1_i32).to_ne_bytes());
    event[4..8].copy_from_slice(&libc::IN_Q_OVERFLOW.to_ne_bytes());
    assert!(concerns(&event));
}
