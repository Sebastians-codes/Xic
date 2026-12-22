//! The screen-share portal xic starts: ours, built by
//! `scripts/install-portal.sh`, or the system's where that cannot run.

use std::fs;
use std::path::Path;
use std::process::Command;

mod script_home;

use script_home::*;
use xic::config;

const OURS: &str = ".local/lib/xic/xdg-desktop-portal-wlr";

/// What `config::PORTAL` starts in `home`, the system's portal being one that
/// says so.
fn started(home: &Path) -> String {
    let system = home.join("system-portal");
    program(&system, "echo \"system $*\"");
    let [shell, arguments @ .., _] = config::PORTAL.argv else {
        panic!("no command");
    };
    let mut command = Command::new(shell);
    let (text, done) = said(command.args(arguments).arg(system).env("HOME", home));
    assert!(done, "{text}");
    text.trim().to_owned()
}

#[test]
fn accepts_our_portal_where_it_runs() {
    let home = fresh("portal-ours");
    program(&home.join(OURS), "echo \"ours $*\"");
    assert_eq!(started(&home), "ours -r");
}

#[test]
fn rejects_our_portal_where_it_is_missing_or_cannot_run() {
    let home = fresh("portal-system");
    assert_eq!(started(&home), "system -r");
    // As one is that a library it was linked to went away from.
    program(&home.join(OURS), "exit 127");
    assert_eq!(started(&home), "system -r");
}

#[test]
fn the_systems_portal_is_the_packages() {
    let last = config::PORTAL.argv.last();
    assert_eq!(last, Some(&"/usr/lib/xdg-desktop-portal-wlr"));
}

fn check(home: &Path) -> bool {
    let mut command = Command::new("sh");
    command.arg(repo().join("scripts/install-portal.sh"));
    said(command.arg("--check").env("HOME", home)).1
}

#[test]
fn accepts_as_installed_only_what_this_script_built_and_runs() {
    let home = fresh("portal-check");
    let version = home.join(OURS).with_extension("version");
    let script = repo().join("scripts/install-portal.sh");
    let (wanted, _) = said(Command::new("sh").arg(script).arg("--version"));
    assert!(!check(&home), "nothing there");
    program(&home.join(OURS), "true");
    assert!(!check(&home), "nobody knows which");
    write(&version, &wanted);
    assert!(check(&home));
    program(&home.join(OURS), "exit 127");
    assert!(!check(&home), "it cannot run");
    program(&home.join(OURS), "true");
    write(&version, "another");
    assert!(!check(&home), "another version");
}

#[test]
fn fedup_builds_it_when_it_is_not_there() {
    let packages = repo().join("profiles/cachyos/packages.toml");
    let packages = fs::read_to_string(packages).unwrap();
    let hook = "{ cmd = \"sh ~/.config/fedup/scripts/install-portal.sh\", \
                unless = \"sh ~/.config/fedup/scripts/install-portal.sh --check\" }";
    assert!(packages.contains(hook));
}
