//! For tests: that a helper process does not outlive a bar that is killed.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Which test this process is to play the bar for.
const PLAYING: &str = "XIQ_TEST_BAR";
const LIMIT: Duration = Duration::from_secs(5);

fn script(dir: &Path, name: &str, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A directory to be all of `PATH`: a stand-in for `program` that notes its
/// pid and stays, and a `pkill` that touches nothing of the desktop's.
fn stand_ins(program: &str) -> PathBuf {
    let name = format!("orphan-{program}-{}", std::process::id());
    let dir = std::env::current_exe().unwrap().with_file_name(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = dir.display();
    script(&dir, program, &format!("echo $$ >'{at}/part' && /bin/mv '{at}/part' '{at}/pid'\nexec /bin/sleep 20"));
    script(&dir, "pkill", "exit 0");
    dir
}

/// Whether process `pid` is still running (a zombie is not).
fn runs(pid: i32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat"));
    stat.is_ok_and(|s| s.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z')))
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(start.elapsed() < LIMIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs `test` again as a process of its own, which `start`s the helper that
/// `program` names; kills that process outright and waits for the helper to
/// end. `test` is the calling test's full name.
pub fn assert_dies_with_its_parent<T>(test: &str, program: &str, start: impl FnOnce() -> T) {
    if std::env::var(PLAYING).is_ok_and(|t| t == test) {
        let _kept = start();
        std::thread::sleep(Duration::from_secs(20));
        return;
    }
    let dir = stand_ins(program);
    let mut bar = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--test-threads=1"])
        .env(PLAYING, test)
        .env("PATH", &dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid: i32 = until("the helper to start", || std::fs::read_to_string(dir.join("pid")).ok()?.trim().parse().ok());
    assert!(runs(pid), "the helper is gone already");
    bar.kill().unwrap();
    bar.wait().unwrap();
    let start = Instant::now();
    while runs(pid) && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let left = runs(pid);
    if left {
        // SAFETY: signals the process this test had started.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    let _ = std::fs::remove_dir_all(dir);
    assert!(!left, "{program} outlived the bar");
}
