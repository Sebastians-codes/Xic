//! What `scripts/e2e.sh` and its driver `e2e.py` do by themselves, without
//! the KWin session they drive.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use scratch::Scratch;

fn scratch(name: &str) -> Scratch {
    Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name)
}

/// What a command printed; it is bounded, as nothing here waits.
fn said(command: &[&str], dir: &Path) -> String {
    let done = Command::new("timeout")
        .arg("2")
        .args(command)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{errors}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

/// Runs `script` with the driver imported as `e2e`; `gi` only has to be there
/// to be imported.
fn driver(dir: &Path, script: &str) -> String {
    let script = format!(
        "import sys, types, os\n\
         gi = types.ModuleType('gi.repository')\n\
         gi.Gio = gi.GLib = None\n\
         sys.modules['gi'] = types.ModuleType('gi')\n\
         sys.modules['gi.repository'] = gi\n\
         sys.path.insert(0, 'scripts')\n\
         import e2e\n\
         dir = sys.argv[1]\n{script}"
    );
    let at = dir.to_str().unwrap();
    said(&["python3", "-I", "-B", "-c", &script, at], dir)
}

/// The pictures the driver takes for saved, of one written so far.
fn pictures(name: &str, written: &[u8]) -> String {
    let dir = scratch(name);
    fs::write(dir.join("shot.png"), written).unwrap();
    driver(&dir, "print(len(e2e.pictures(dir)))")
}

const START: &[u8] = b"\x89PNG\r\n\x1a\n....";
const END: &[u8] = b"\0\0\0\0IEND\xaeB`\x82";

#[test]
fn a_screenshot_written_to_its_end_is_saved() {
    assert_eq!(pictures("whole", &[START, END].concat()), "1");
}

#[test]
fn a_screenshot_still_being_written_is_not_saved_yet() {
    assert_eq!(pictures("half", START), "0");
}

#[test]
fn a_failing_picture_of_glxgears_is_taken_while_it_runs() {
    let dir = scratch("gears");
    let gears = dir.join("glxgears");
    let script = "#!/bin/sh\ntrap 'touch \"$0.ended\"; exit' TERM\ntouch \"$0.up\"\n\
                  while :; do sleep 0.01; done\n";
    fs::write(&gears, script).unwrap();
    fs::set_permissions(&gears, fs::Permissions::from_mode(0o755)).unwrap();
    let out = driver(
        &dir,
        "def never(what, check, seconds=0):\n\
         \x20   while not os.path.exists(dir + '/glxgears.up'): pass\n\
         \x20   raise e2e.Failed(what)\n\
         e2e.until = never\n\
         e2e.screenshot = lambda: os.path.exists(dir + '/glxgears.ended')\n\
         e2e.save = lambda ended, path: print('ended' if ended else 'running')\n\
         session = types.SimpleNamespace(keep=dir, renderer='vulkan')\n\
         try: e2e.Session.gears(session, ':0', lambda: False)\n\
         except e2e.Failed: pass\n",
    );
    assert_eq!(out, "running");
}

/// The folder a run keeps its logs in, under `base`.
fn folder(dir: &Path, base: &Path) -> String {
    let script = "source scripts/lib.sh; run_folder \"$1\"";
    let base = base.to_str().unwrap();
    said(&["bash", "-euc", script, "bash", base], dir)
}

#[test]
fn each_run_keeps_its_logs_in_a_folder_of_its_own() {
    let dir = scratch("folders");
    let base = dir.join("e2e");
    let (one, two) = (folder(&dir, &base), folder(&dir, &base));
    assert_ne!(one, two);
    assert!(Path::new(&one).is_dir() && Path::new(&two).is_dir());
    assert!(one.starts_with(base.to_str().unwrap()), "{one}");
}

#[test]
fn folders_of_runs_long_over_go_and_others_stay() {
    let dir = scratch("old");
    let base = dir.join("e2e");
    let (old, new) = (base.join("run.old"), base.join("run.new"));
    let other = base.join("mine");
    for made in [&old, &new, &other] {
        fs::create_dir_all(made).unwrap();
    }
    for aged in [&old, &other] {
        said(&["touch", "-d", "2 days ago", aged.to_str().unwrap()], &dir);
    }
    folder(&dir, &base);
    assert_eq!(
        (old.exists(), new.exists(), other.exists()),
        (false, true, true)
    );
}
