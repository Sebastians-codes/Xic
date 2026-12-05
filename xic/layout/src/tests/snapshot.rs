//! Dumps compared with approved files; `XIC_BLESS=1` approves the new text.

use std::path::Path;

use super::*;

fn compare(path: &Path, actual: &str, bless: bool) -> Result<(), String> {
    if bless {
        return std::fs::write(path, actual).map_err(|e| e.to_string());
    }
    let approved = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match approved == actual {
        true => Ok(()),
        false => Err(format!(
            "{} differs (XIC_BLESS=1 approves)\n--- approved\n{approved}--- actual\n{actual}",
            path.display()
        )),
    }
}

fn assert_snapshot(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/tests/snapshots")
        .join(format!("{name}.txt"));
    let bless = std::env::var_os("XIC_BLESS").is_some_and(|v| v == "1");
    if let Err(message) = compare(&path, actual, bless) {
        panic!("{message}");
    }
}

#[test]
fn dump_of_a_desk() {
    let mut desk = Desk::new();
    desk.open_n::<3>();
    desk.act(Action::ConsumeOrExpel(Horizontal::Left));
    desk.act(Action::CyclePresetWidth);
    desk.go(2);
    desk.open();
    desk.act(Action::TogglePinFull);
    desk.go(7);
    desk.open();
    desk.act(Action::ToggleFullscreen);
    desk.go(1);
    assert_snapshot("desk", &desk.layout.dump());
}

#[test]
fn dump_without_monitors() {
    let mut desk = Desk::unplugged(config(5));
    desk.open();
    assert_snapshot("unplugged", &desk.layout.dump());
}

#[test]
fn snapshot_accepts_equal_text_and_rejects_other() {
    // Beside the test binary, in the build directory; this run's alone.
    let probe = format!("probe-{}", std::process::id());
    let path = std::env::current_exe().unwrap().with_extension(probe);
    compare(&path, "a\n", true).unwrap();
    assert_eq!(compare(&path, "a\n", false), Ok(()));
    assert!(compare(&path, "b\n", false).is_err());
    std::fs::remove_file(path).unwrap();
}
