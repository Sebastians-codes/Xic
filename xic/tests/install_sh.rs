//! `install.sh`: everything at once, in a home of its own with stand-ins for
//! cargo and sudo, and with a folder of its own for the PAM service.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

mod script_home;

use script_home::checkout::*;
use script_home::*;

const LINKS: [(&str, &str); 4] = [
    ("xic-session.target", ".config/systemd/user"),
    ("xic-shutdown.target", ".config/systemd/user"),
    ("xic-portals.conf", ".config/xdg-desktop-portal"),
    ("xic.portal", ".local/share/xdg-desktop-portal/portals"),
];

struct Machine {
    root: Scratch,
    home: Scratch,
}

impl Machine {
    fn new(name: &str) -> Machine {
        let root = checkout(name);
        let home = fresh(&format!("{name}-home"));
        let files = LINKS.map(|(file, _)| format!("session/{file}"));
        let files = files.iter().map(String::as_str);
        for file in files.chain(["install.sh", "pam/xiq-lock"]) {
            let text = fs::read_to_string(repo().join(file)).unwrap();
            write(&root.join(file), &text);
        }
        fs::create_dir_all(home.join("pam.d")).unwrap();
        // What it "builds" says the version of the sources, as the real ones do.
        let cargo = format!(
            "[ \"$1\" = --version ] && exit 0\necho \"cargo $5\" >>{ran}\n\
             [ ! -e {home}/broken ] || exit 101\nmkdir -p \"$7/bin\"\n\
             printf '#!/bin/sh\\necho \"%s %s\"\\n' \"$5\" \"$(sh {root}/scripts/source-version.sh \"$5\")\" >\"$7/bin/$5\"\n\
             chmod 755 \"$7/bin/$5\"",
            ran = home.join("ran").display(),
            home = home.display(),
            root = root.display(),
        );
        program(&home.join(".cargo/bin/cargo"), &cargo);
        let sudo = format!(
            "echo \"sudo $1\" >>{ran}\n[ \"$1\" = setcap ] && exec touch {home}/cap\nexec \"$@\"",
            ran = home.join("ran").display(),
            home = home.display(),
        );
        program(&home.join("stubs/sudo"), &sudo);
        let cap = home.join("cap");
        let getcap = format!("[ ! -e {} ] || echo cap_sys_nice=ep", cap.display());
        program(&home.join("stubs/getcap"), &getcap);
        // No session of whoever runs the tests is to be found.
        program(&home.join("stubs/pgrep"), "exit 1");
        Machine { root, home }
    }

    /// What it said, and whether it succeeded.
    fn install(&self) -> (String, bool) {
        let path = format!("{}:/usr/bin:/bin", self.home.join("stubs").display());
        let mut command = Command::new("sh");
        command.arg(self.root.join("install.sh")).env_clear();
        command.env("HOME", &*self.home).env("PATH", path);
        command.env("XIC_PAM_DIR", self.home.join("pam.d"));
        said(&mut command)
    }

    /// What was run since last asked, in order.
    fn ran(&self) -> Vec<String> {
        let file = self.home.join("ran");
        let ran = fs::read_to_string(&file).unwrap_or_default();
        let _ = fs::remove_file(file);
        ran.lines().map(str::to_owned).collect()
    }

    fn link(&self, (file, folder): (&str, &str)) -> PathBuf {
        self.home.join(folder).join(file)
    }

    fn ours(&self, file: &str) -> PathBuf {
        fs::canonicalize(&self.root)
            .unwrap()
            .join("session")
            .join(file)
    }
}

#[test]
fn one_run_installs_everything_and_the_next_finds_nothing_to_do() {
    let m = Machine::new("all");
    let (text, done) = m.install();
    assert!(done, "{text}");
    assert_eq!(
        m.ran(),
        ["cargo xiq", "cargo xic", "sudo setcap", "sudo install"]
    );
    for link in LINKS {
        assert_eq!(fs::read_link(m.link(link)).unwrap(), m.ours(link.0));
    }
    let pam = fs::read_to_string(m.home.join("pam.d/xiq-lock")).unwrap();
    assert!(pam.contains("include     login"), "{pam}");
    let (text, done) = m.install();
    assert!(done, "{text}");
    assert!(m.ran().is_empty(), "{text}");
}

#[test]
fn only_what_changed_is_built_again() {
    let m = Machine::new("changed");
    assert!(m.install().1);
    m.ran();
    write(&m.root.join("xiq/src/main.rs"), "two");
    assert!(m.install().1);
    assert_eq!(m.ran(), ["cargo xiq"]);
}

#[test]
fn a_file_of_the_users_own_stays_and_a_link_that_leads_nowhere_does_not() {
    let m = Machine::new("own");
    let (own, dead) = (m.link(LINKS[2]), m.link(LINKS[0]));
    write(&own, "mine");
    fs::create_dir_all(dead.parent().unwrap()).unwrap();
    symlink("/gone/xic-session.target", &dead).unwrap();
    let (text, done) = m.install();
    assert!(done && text.contains("so it stays"), "{text}");
    assert_eq!(fs::read_to_string(&own).unwrap(), "mine");
    assert_eq!(fs::read_link(&dead).unwrap(), m.ours(LINKS[0].0));
}

/// Nothing half done that looks done: what follows a failed build is left out.
#[test]
fn a_build_that_fails_ends_it_with_an_error() {
    let m = Machine::new("broken");
    write(&m.home.join("broken"), "");
    let (text, done) = m.install();
    assert!(!done && !text.contains("Installed"), "{text}");
    assert_eq!(m.ran(), ["cargo xiq"]);
}

#[test]
fn without_a_cargo_that_works_or_as_root_it_changes_nothing() {
    let m = Machine::new("refused");
    program(&m.home.join("stubs/id"), "echo 0");
    assert!(!m.install().1, "as root");
    fs::remove_file(m.home.join("stubs/id")).unwrap();
    program(&m.home.join(".cargo/bin/cargo"), "exit 1");
    assert!(!m.install().1, "no toolchain");
    assert!(m.ran().is_empty());
    assert!(!Path::new(&m.link(LINKS[0])).exists());
}
