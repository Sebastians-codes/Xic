//! `scripts/sweep-builds.sh` on made-up checkouts and build directories, with
//! stand-ins for cargo and git.

#[path = "../src/scratch.rs"]
mod scratch;

use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use scratch::Scratch;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/sweep-builds.sh");

/// A machine of its own: checkouts, their build directories, and a `cargo`
/// and a `git` that answer for them.
struct Machine {
    at: Scratch,
    worktrees: Vec<PathBuf>,
}

impl Machine {
    fn new(name: &str) -> Machine {
        let at = Scratch::under(Path::new(env!("CARGO_TARGET_TMPDIR")), name);
        let bin = at.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let cargo = "#!/bin/sh\nread -r d <builddir || exit 1\n[ \"$d\" != fail ] || exit 1\n\
                     printf '{\"build_directory\":\"%s\"}\\n' \"$d\"\n";
        let git = "#!/bin/sh\ncat \"$FAKE_WORKTREES\"\n";
        // A directory's size and the disk's free room, where a test says one.
        let du = "#!/bin/sh\n[ -n \"$FAKE_KIB\" ] || exec /usr/bin/du \"$@\"\n\
                  printf '%s\\t%s\\n' \"$FAKE_KIB\" \"$3\"\n";
        let df =
            "#!/bin/sh\nprintf 'head\\ndisk 0 0 %s 0%% /\\n' \"${FAKE_FREE_KIB:-1000000000}\"\n";
        for (name, text) in [("cargo", cargo), ("git", git), ("du", du), ("df", df)] {
            fs::write(bin.join(name), text).unwrap();
            fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut machine = Machine {
            at,
            worktrees: Vec::new(),
        };
        let own = machine.worktree("own", "00/own");
        fs::create_dir_all(own.join("xic/scripts")).unwrap();
        let script = own.join("xic/scripts/sweep-builds.sh");
        fs::copy(SCRIPT, &script).unwrap();
        machine
    }

    fn build(&self, hash: &str) -> PathBuf {
        self.build_of("xic", hash)
    }

    fn build_of(&self, workspace: &str, hash: &str) -> PathBuf {
        self.at
            .join("cache")
            .join(workspace)
            .join("build")
            .join(hash)
    }

    /// The workspace `of` a program in `tree`, building in `hash`, with what it
    /// built.
    fn beside(&self, tree: &Path, of: &str, hash: &str) -> PathBuf {
        let dir = self.build_of(of, hash);
        let workspace = tree.join(of);
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("Cargo.toml"), "").unwrap();
        fs::write(workspace.join("builddir"), format!("{}\n", dir.display())).unwrap();
        fill(&dir, None);
        dir
    }

    /// A checkout that says it builds in `hash`, or fails to say.
    fn checkout(&self, name: &str, hash: &str) -> PathBuf {
        let tree = self.at.join(name);
        fs::create_dir_all(tree.join("xic")).unwrap();
        fs::write(tree.join("xic/Cargo.toml"), "").unwrap();
        let said = match hash {
            "fail" => "fail".to_owned(),
            _ => self.build(hash).display().to_string(),
        };
        fs::write(tree.join("xic/builddir"), said + "\n").unwrap();
        tree
    }

    fn worktree(&mut self, name: &str, hash: &str) -> PathBuf {
        let tree = self.checkout(name, hash);
        self.worktrees.push(tree.clone());
        tree
    }

    /// A build directory with a megabyte in its incremental caches and one in
    /// its programs, naming `owner` as the checkout that wrote it.
    fn built(&self, hash: &str, owner: Option<&Path>) -> PathBuf {
        let dir = self.build(hash);
        fill(&dir, owner.map(|o| o.join("xic")));
        dir
    }

    fn sweep(&self, arguments: &[&str], settings: &[(&str, &str)]) -> String {
        let listed: String = self
            .worktrees
            .iter()
            .map(|t| format!("worktree {}\n\n", t.display()))
            .collect();
        let list = self.at.join("worktrees");
        fs::write(&list, listed).unwrap();
        let path = std::env::var("PATH").unwrap();
        let path = format!("{}:{path}", self.at.join("bin").display());
        let output = Command::new(self.at.join("own/xic/scripts/sweep-builds.sh"))
            .args(arguments)
            .env("PATH", path)
            .env("FAKE_WORKTREES", list)
            .envs(settings.iter().copied())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{said}{output:?}");
        said
    }
}

/// A megabyte in a build directory's incremental caches and one in its
/// programs, naming `workspace` as the one that wrote it.
fn fill(dir: &Path, workspace: Option<PathBuf>) {
    for part in ["debug/incremental", "debug/deps"] {
        fs::create_dir_all(dir.join(part)).unwrap();
        fs::write(dir.join(part).join("data"), vec![1; 1 << 20]).unwrap();
    }
    if let Some(workspace) = workspace {
        let named = workspace.display().to_string();
        fs::write(dir.join("checkout"), named + "\n").unwrap();
    }
}

#[test]
fn deletes_the_directory_of_a_checkout_that_is_gone_and_only_that() {
    let mut m = Machine::new("sweep-gone");
    let other = m.worktree("other", "11/other");
    let copy = m.checkout("copy", "22/copy");
    let gone = m.at.join("gone");
    let live = m.built("11/other", Some(&other));
    let copied = m.built("22/copy", Some(&copy));
    let orphan = m.built("33/gone", Some(&gone));

    let said = m.sweep(&["--dry-run"], &[]);
    assert!(said.contains("would delete"), "{said}");
    assert!(orphan.exists(), "{said}");
    assert!(!m.build("00/own").exists(), "a dry run made it: {said}");

    let said = m.sweep(&[], &[]);
    assert!(!orphan.exists() && !m.build("33").exists(), "{said}");
    assert!(live.exists() && copied.exists(), "{said}");
    let named = fs::read_to_string(m.build("00/own").join("checkout")).unwrap();
    assert_eq!(named.trim(), m.at.join("own/xic").display().to_string());
}

#[test]
fn keeps_the_directory_of_a_checkout_standing_without_its_workspace() {
    let mut m = Machine::new("sweep-old-commit");
    let other = m.worktree("other", "11/other");
    let live = m.built("11/other", Some(&other));
    fs::remove_dir_all(other.join("xic")).unwrap();
    let none = [("XIC_BUILD_IDLE_HOURS", "0"), ("XIC_BUILD_CAP_GB", "0")];
    let said = m.sweep(&[], &none);
    assert!(live.exists(), "{said}");
    fs::remove_dir_all(&other).unwrap();
    let said = m.sweep(&[], &[]);
    assert!(!live.exists(), "{said}");
}

#[test]
fn keeps_a_directory_nobody_is_named_for_until_idle_or_over_the_cap() {
    let mut m = Machine::new("sweep-unnamed");
    m.worktree("other", "11/other");
    let live = m.built("11/other", None);
    let unnamed = m.built("44/unnamed", None);

    let said = m.sweep(&[], &[]);
    assert!(unnamed.exists() && live.exists(), "{said}");

    // Over the cap: it goes, a live checkout's does not, however large.
    let said = m.sweep(&[], &[("XIC_BUILD_CAP_GB", "0")]);
    assert!(!unnamed.exists() && live.exists(), "{said}");
    assert!(said.contains("still over"), "{said}");

    let unnamed = m.built("44/unnamed", None);
    let said = m.sweep(&[], &[("XIC_BUILD_IDLE_HOURS", "0")]);
    assert!(!unnamed.exists() && live.exists(), "{said}");
}

#[test]
fn leaves_what_is_being_built_in_and_what_may_belong_to_a_silent_checkout() {
    let mut m = Machine::new("sweep-busy");
    let gone = m.at.join("gone");
    let busy = m.built("33/busy", Some(&gone));
    let lock = File::create(busy.join("debug/.cargo-build-lock")).unwrap();
    lock.lock().unwrap();
    let said = m.sweep(&[], &[]);
    assert!(busy.exists() && said.contains("being built in"), "{said}");
    drop(lock);
    let said = m.sweep(&[], &[]);
    assert!(!busy.exists(), "{said}");

    m.worktree("silent", "fail");
    let unnamed = m.built("44/unnamed", None);
    let none = [("XIC_BUILD_IDLE_HOURS", "0"), ("XIC_BUILD_CAP_GB", "0")];
    let said = m.sweep(&[], &none);
    assert!(unnamed.exists(), "{said}");
}

#[test]
fn trims_only_its_own_incremental_caches_first_then_its_dev_build() {
    let mut m = Machine::new("sweep-own");
    m.worktree("other", "11/other");
    let other = m.built("11/other", None);
    let own = m.built("00/own", None);

    let said = m.sweep(&[], &[]);
    assert!(own.join("debug/incremental").exists(), "{said}");
    let said = m.sweep(&[], &[("XIC_BUILD_OWN_CAP_GB", "0")]);
    assert!(!own.join("debug").exists() && own.exists(), "{said}");
    assert!(other.join("debug/incremental").exists(), "{said}");
}

const OTHERS: [&str; 5] = ["xiq", "files", "pulse", "copies", "shots"];

#[test]
fn sweeps_the_other_programs_directories_by_the_same_rules() {
    for of in OTHERS {
        let mut m = Machine::new(&format!("sweep-{of}"));
        let other = m.worktree("other", "11/other");
        let gone = m.at.join("gone");
        let own = m.beside(&m.at.join("own"), of, "00/own");
        let live = m.beside(&other, of, "11/other");
        let orphan = m.build_of(of, "33/gone");
        fill(&orphan, Some(gone.join(of)));

        let none = [("XIC_BUILD_IDLE_HOURS", "0"), ("XIC_BUILD_CAP_GB", "0")];
        let said = m.sweep(&[], &none);
        assert!(!orphan.exists(), "{said}");
        assert!(live.exists() && own.exists(), "{said}");
        let named = fs::read_to_string(own.join("checkout")).unwrap();
        assert_eq!(
            named.trim(),
            m.at.join("own").join(of).display().to_string()
        );
    }
}

/// Copies of a program must not run what another built.
#[test]
fn every_checkout_of_the_other_programs_builds_apart() {
    OTHERS.into_iter().for_each(builds_apart);
}

fn builds_apart(of: &str) {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join(of);
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(&workspace)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_BUILD_DIR")
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    let target = workspace.join("target");
    let programs = format!("\"target_directory\":\"{}\"", target.display());
    assert!(said.contains(&programs), "{said}");
    let rest = said.split("\"build_directory\":\"").nth(1).unwrap();
    let rest = rest.split('"').next().unwrap();
    let apart = Path::new(rest).parent().unwrap().parent().unwrap();
    let place = Path::new(".cache").join(of).join("build");
    assert!(apart.ends_with(place), "{rest}");
}

/// Kibibytes, as the stand-ins take them.
fn gib(count: u64) -> String {
    (count << 20).to_string()
}

#[test]
fn its_own_may_take_ten_gigabytes_unless_said_otherwise() {
    let m = Machine::new("sweep-default-cap");
    m.built("00/own", None);
    let said = m.sweep(&["--dry-run"], &[("FAKE_KIB", &gib(9))]);
    assert!(!said.contains("would delete"), "{said}");
    let said = m.sweep(&["--dry-run"], &[("FAKE_KIB", &gib(11))]);
    assert!(said.contains("00/own/debug/incremental"), "{said}");
}

#[test]
fn a_disk_low_on_room_costs_its_own_incremental_caches_and_no_more() {
    let mut m = Machine::new("sweep-low-disk");
    let other = m.worktree("other", "11/other");
    let theirs = m.built("11/other", Some(&other));
    let own = m.built("00/own", None);
    let shell = m.beside(&m.at.join("own"), "xiq", "00/own");

    let said = m.sweep(&[], &[("FAKE_FREE_KIB", &gib(31))]);
    assert!(own.join("debug/incremental").exists(), "{said}");

    let low = [("FAKE_FREE_KIB", gib(29))];
    let low: Vec<_> = low.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let said = m.sweep(&["--dry-run"], &low);
    assert!(said.contains("would delete"), "{said}");
    assert!(own.join("debug/incremental").exists(), "{said}");

    let said = m.sweep(&[], &low);
    for dir in [&own, &shell] {
        assert!(!dir.join("debug/incremental").exists(), "{said}");
        assert!(dir.join("debug/deps").exists(), "{said}");
    }
    assert!(theirs.join("debug/incremental").exists(), "{said}");
}
