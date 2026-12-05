//! What `scripts/prio.sh` would run, with `echo` in place of `sudo setcap`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/prio.sh");

fn script(setcap: &str) -> Command {
    let mut command = Command::new(SCRIPT);
    command.env("XIC_SETCAP", setcap);
    command
}

fn folder(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let dir = dir.join(format!("prio-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A file that passes for a binary; nothing here runs it.
fn binary(path: &Path, mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn accepts_a_given_binary_also_through_a_link_and_says_a_rebuild_drops_it() {
    let dir = folder("given");
    let built = dir.join("xic");
    binary(&built, 0o755);
    let link = dir.join("link");
    std::os::unix::fs::symlink(&built, &link).unwrap();
    for given in [&built, &link] {
        let output = script("echo").arg(given).output().unwrap();
        assert!(output.status.success());
        let said = said(&output);
        let run = format!("cap_sys_nice=ep {}\n", built.display());
        assert!(said.starts_with(&run), "{said}");
        assert!(said.contains("until it is built again"), "{said}");
    }
}

#[test]
fn accepts_the_release_build_where_none_is_given() {
    let target = folder("default");
    let built = target.join("release/xic");
    binary(&built, 0o755);
    let mut command = script("echo");
    let output = command.env("CARGO_TARGET_DIR", &target).output().unwrap();
    assert!(output.status.success());
    let run = format!("cap_sys_nice=ep {}\n", built.display());
    assert!(said(&output).starts_with(&run), "{}", said(&output));
}

#[test]
fn rejects_what_is_no_binary_without_asking_for_anything() {
    let dir = folder("none");
    let plain = dir.join("plain");
    binary(&plain, 0o644);
    for given in [dir.join("missing"), plain, dir.clone()] {
        let output = script("echo").arg(&given).output().unwrap();
        assert!(!output.status.success(), "{}", given.display());
        assert_eq!(said(&output), "", "{}", given.display());
    }
    let mut command = script("echo");
    let output = command.env("CARGO_TARGET_DIR", &dir).output().unwrap();
    assert!(!output.status.success(), "nothing built");
    assert_eq!(said(&output), "");
}

#[test]
fn rejects_calling_it_done_when_setting_it_failed() {
    let built = folder("refused").join("xic");
    binary(&built, 0o755);
    let output = script("false").arg(&built).output().unwrap();
    assert!(!output.status.success());
    assert_eq!(said(&output), "");
}
