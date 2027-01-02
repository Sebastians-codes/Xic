//! `install.sh`: everything at once, in a home of its own with stand-ins for
//! cargo, rustup, pacman and sudo, and with folders of its own for the PAM
//! service, the login screen and what the kernel says of the machine.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

mod script_home;

use script_home::checkout::*;
use script_home::*;

const LINKS: [(&str, &str); 5] = [
    ("xic-session.target", ".config/systemd/user"),
    ("xic-shutdown.target", ".config/systemd/user"),
    ("xic-portals.conf", ".config/xdg-desktop-portal"),
    ("xic.portal", ".local/share/xdg-desktop-portal/portals"),
    ("pulse-record.service", ".config/systemd/user"),
];

const ENTRIES: &str = ".local/share/applications";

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
        for file in files.chain(["install.sh", "pam/xiq-lock", "session/xic.desktop"]) {
            let text = fs::read_to_string(repo().join(file)).unwrap();
            write(&root.join(file), &text);
        }
        fs::create_dir_all(home.join("pam.d")).unwrap();
        // What it "builds" says the version of the sources, as the real ones do.
        let cargo = format!(
            "[ \"$1\" = --version ] && exit 0\necho \"cargo $5\" >>{ran}\n\
             ! grep -sqx \"$5\" {home}/broken || exit 101\nmkdir -p \"$7/bin\"\n\
             printf '#!/bin/sh\\necho \"%s %s\"\\n' \"$5\" \"$(sh \"{root}/scripts/source-version.sh\" \"$5\")\" >\"$7/bin/$5\"\n\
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
        // Installed is all that is not named in `missing`.
        let pacman = format!(
            "if [ \"$1\" = -T ]; then\nshift\nstatus=0\n\
             for p; do ! grep -sqx \"$p\" {home}/missing || {{ echo \"$p\"; status=127; }}; done\n\
             exit $status\nfi\n\
             echo \"pacman $*\" >>{ran}\n[ ! -e {home}/no-packages ] || exit 1\nrm {home}/missing",
            ran = home.join("ran").display(),
            home = home.display(),
        );
        program(&home.join("stubs/pacman"), &pacman);
        program(&home.join("stubs/rustup"), "exit 1");
        // hyq is neither fetched nor built, wherever it would go.
        let note = |what: &str| format!("echo \"{what}\" >>{}", home.join("ran").display());
        let clone = note("git clone ${2##*/} ${3##*/}");
        let git = format!("[ \"$1\" = clone ] || exec /usr/bin/git \"$@\"\n{clone}");
        program(&home.join("stubs/git"), &git);
        program(&home.join("stubs/make"), &note("make ${2##*/} $3"));
        // No session of whoever runs the tests is to be found.
        program(&home.join("stubs/pgrep"), "exit 1");
        Machine { root, home }
    }

    /// What it said, and whether it succeeded.
    fn install(&self) -> (String, bool) {
        self.install_with(&[])
    }

    fn install_with(&self, arguments: &[&str]) -> (String, bool) {
        let path = format!("{}:/usr/bin:/bin", self.home.join("stubs").display());
        let mut command = Command::new("sh");
        command.arg(self.root.join("install.sh")).args(arguments);
        command.env_clear();
        command.env("HOME", &*self.home).env("PATH", path);
        command.env("XIC_PAM_DIR", self.home.join("pam.d"));
        command.env("XIC_LOGIN_DIR", self.home.join("logins"));
        command.env("XIC_SYS_DIR", self.home.join("sys"));
        command.env("XIC_APPS_DIR", self.home.join("applications"));
        said(&mut command)
    }

    fn lacks(&self, packages: &[&str]) {
        write(&self.home.join("missing"), &packages.join("\n"));
    }

    /// Gives it a graphics card of the PCI vendor.
    fn card(&self, number: u32, vendor: &str) {
        let card = format!("sys/class/drm/card{number}/device/vendor");
        write(&self.home.join(card), &format!("{vendor}\n"));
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
        [
            "cargo xiq",
            "cargo xic",
            "sudo setcap",
            "sudo install",
            "sudo install",
            "cargo files",
            "cargo pulse",
            "cargo copies",
            "cargo shots"
        ]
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

/// In a folder no login screen has made yet; and again once the repo is
/// elsewhere, or what it says has changed.
#[test]
fn the_login_screen_gets_an_entry_that_starts_it_unlocked() {
    let m = Machine::new("login-é");
    let entry = m.home.join("logins/xic.desktop");
    assert!(m.install().1);
    let text = fs::read_to_string(&entry).unwrap();
    let root = fs::canonicalize(&m.root).unwrap();
    let script = format!("{}/scripts/xic-session.sh", root.display());
    assert!(repo().join("scripts/xic-session.sh").exists());
    let line = format!("Exec=/bin/sh {script} --unlocked");
    assert!(text.lines().any(|l| l == line), "{text}");
    // SDDM looks for that as a user who cannot see into a home.
    assert!(!text.contains("TryExec"), "{text}");
    write(
        &entry,
        "[Desktop Entry]\nExec=/bin/sh /elsewhere/xic-session.sh",
    );
    m.ran();
    assert!(m.install().1);
    assert_eq!(m.ran(), ["sudo install"]);
    assert_eq!(fs::read_to_string(&entry).unwrap(), text);
}

/// cosmic-greeter puts the entry's names and its line, unquoted, into one
/// command that greetd hands to a shell: a `;` between two names ends it there,
/// and the login is back at the greeter without a word.
#[test]
fn the_entry_starts_the_session_from_cosmic_greeter_too() {
    let m = Machine::new("cosmic");
    assert!(m.install().1);
    let text = fs::read_to_string(m.home.join("logins/xic.desktop")).unwrap();
    let value = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).unwrap();
    let names = value("DesktopNames=");
    let first = names.split(':').next().unwrap();
    write(
        &m.root.join("scripts/xic-session.sh"),
        "echo \"started $* as $XDG_SESSION_DESKTOP\"",
    );
    let line = format!(
        "exec /usr/bin/env XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP={names} \
         XDG_SESSION_DESKTOP={first} {}",
        value("Exec=")
    );
    let (text, done) = said(Command::new("/bin/sh").env_clear().args(["-c", &line]));
    assert!(done, "{text}");
    assert_eq!(text.trim(), "started --unlocked as xic");
}

/// Quotes would not help: login screens take the line apart at every space.
#[test]
fn a_folder_whose_name_an_entry_cannot_have_is_said_and_all_else_installed() {
    let m = Machine::new("per%cent");
    let (text, done) = m.install();
    assert!(done && text.contains("Installed."), "{text}");
    assert!(!m.home.join("logins/xic.desktop").exists());
    assert!(m.home.join("pam.d/xiq-lock").exists());
}

#[test]
fn only_what_changed_is_built_again() {
    let m = Machine::new("changed");
    assert!(m.install().1);
    m.ran();
    write(&m.root.join("xiq/src/main.rs"), "two");
    assert!(m.install().1);
    assert_eq!(m.ran(), ["cargo xiq"]);
    write(&m.root.join("pulse/src/main.rs"), "two");
    assert!(m.install().1);
    assert_eq!(m.ran(), ["cargo pulse"]);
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
    write(&m.home.join("broken"), "xiq");
    let (text, done) = m.install();
    assert!(!done && !text.contains("Installed"), "{text}");
    assert_eq!(m.ran(), ["cargo xiq"]);
}

/// A login needs none of the programs for the terminal: one that does not build leaves the
/// session whole, and the next run goes on with it.
#[test]
fn a_program_that_does_not_build_takes_nothing_from_the_session() {
    let m = Machine::new("broken-files");
    write(&m.home.join("broken"), "files");
    let (text, done) = m.install();
    assert!(!done && !text.contains("Installed"), "{text}");
    assert!(m.home.join("logins/xic.desktop").exists());
    assert!(!m.home.join(ENTRIES).join("files.desktop").exists());
    m.ran();
    fs::remove_file(m.home.join("broken")).unwrap();
    assert!(m.install().1);
    let left = ["files", "pulse", "copies", "shots"];
    assert_eq!(m.ran(), left.map(|name| format!("cargo {name}")));
}

#[test]
fn files_and_pulse_get_a_place_in_the_launcher_and_take_nobodys() {
    let m = Machine::new("launcher");
    let entry = |name: &str| m.home.join(ENTRIES).join(format!("{name}.desktop"));
    write(
        &entry("pulse"),
        "[Desktop Entry]\nExec=/opt/pulse/bin/pulse\n",
    );
    assert!(m.install().1);
    let bin = m.home.join(".local/bin/files").display().to_string();
    let text = fs::read_to_string(entry("files")).unwrap();
    assert!(text.contains(&format!("\nExec={bin} %F\n")), "{text}");
    let icon = m
        .home
        .join(".local/share/icons/hicolor/scalable/apps/files.svg");
    assert!(icon.exists());
    // What kind shots' own files are is told too, so that they open in it.
    let kind = m.home.join(".local/share/mime/packages/xic-shots.xml");
    assert!(fs::read_to_string(kind).unwrap().contains("*.shots"));
    let text = fs::read_to_string(entry("pulse")).unwrap();
    assert!(text.contains("/opt/pulse"), "another program's: {text}");
    m.ran();
    let (text, done) = m.install();
    assert!(done && m.ran().is_empty(), "{text}");
    // One from an earlier version is ours to change.
    write(
        &entry("files"),
        &format!("[Desktop Entry]\nExec={bin} %f\n"),
    );
    assert!(m.install().1);
    assert_eq!(m.ran(), ["cargo files"]);
    let text = fs::read_to_string(entry("files")).unwrap();
    assert!(text.contains("Icon=files"), "{text}");
}

#[test]
fn what_is_missing_is_installed_first_and_only_what_this_machine_needs() {
    let m = Machine::new("packages");
    // Neither a terminal nor another compositor is put on somebody unasked.
    let choices = ["ghostty", "foot", "niri", "hyprland"];
    let others = ["vulkan-radeon", "vulkan-intel", "brightnessctl"];
    m.lacks(&[&["librsvg"][..], &choices, &others].concat());
    let (text, done) = m.install();
    assert!(done, "{text}");
    let ran = m.ran();
    assert_eq!(
        ran[..3],
        [
            "sudo pacman",
            "pacman -S --needed --noconfirm librsvg",
            "cargo xiq"
        ]
    );
    m.card(1, "0x1002");
    write(&m.home.join("sys/class/backlight/panel/brightness"), "1");
    m.lacks(&others);
    assert!(m.install().1);
    let laptop = "pacman -S --needed --noconfirm vulkan-radeon brightnessctl";
    assert_eq!(m.ran(), ["sudo pacman", laptop]);
}

/// Replacing one is a question pacman asks, and nobody is asked anything.
#[test]
fn a_sound_server_that_is_there_stays() {
    let m = Machine::new("sound");
    m.lacks(&["pipewire-pulse", "pipewire-jack"]);
    assert!(m.install().1);
    assert_eq!(m.ran()[0], "cargo xiq", "PulseAudio and JACK are there");
    let both = ["pulse-native-provider", "pipewire-pulse"];
    m.lacks(&[&both[..], &["jack", "pipewire-jack"]].concat());
    assert!(m.install().1);
    let pacman = "pacman -S --needed --noconfirm pipewire-pulse pipewire-jack";
    assert_eq!(m.ran(), ["sudo pacman", pacman]);
}

#[test]
fn a_terminal_is_installed_if_named_and_only_hinted_at_otherwise() {
    let m = Machine::new("terminal");
    let none = ["ghostty", "foot", "make", "clang", "lld"];
    assert!(!m.install().0.contains("no terminal"), "there are some");
    m.ran();
    m.lacks(&none);
    let (text, done) = m.install();
    assert!(done && text.contains("no terminal"), "{text}");
    assert!(m.ran().is_empty());
    // Another one is as good: it can be chosen in the settings.
    let entry = m.home.join("applications/kitty.desktop");
    write(
        &entry,
        "[Desktop Entry]\nCategories=System;TerminalEmulator;\n",
    );
    assert!(!m.install().0.contains("no terminal"));
    fs::remove_file(entry).unwrap();
    for name in ["ghostty", "foot"] {
        m.lacks(&none);
        assert!(m.install_with(&["--terminal", name]).1);
        let pacman = format!("pacman -S --needed --noconfirm {name}");
        assert_eq!(m.ran(), ["sudo pacman", &pacman]);
    }
    for unknown in [&["--terminal", "xterm"][..], &["--terminal"]] {
        assert!(!m.install_with(unknown).1);
    }
    assert!(m.ran().is_empty());
}

#[test]
fn hyq_is_cloned_and_built_last_and_only_if_it_is_not_there() {
    let m = Machine::new("hyq");
    assert!(m.install().1);
    m.ran();
    let hyq = ["--terminal", "hyq"];
    let none = ["ghostty", "foot", "make", "clang", "lld"];
    let tools = "pacman -S --needed --noconfirm make clang lld";
    m.lacks(&none);
    assert!(m.install_with(&hyq).1);
    let built = ["git clone hyq.git hyq", "make hyq install"];
    assert_eq!(m.ran(), [&["sudo pacman", tools][..], &built].concat());
    // The server does not answer: a failure, with all else in place.
    let git = m.home.join("stubs/git");
    let works = fs::read_to_string(&git).unwrap();
    program(&git, "[ \"$1\" != clone ] && exec /usr/bin/git \"$@\"");
    m.lacks(&none);
    let (text, done) = m.install_with(&hyq);
    assert!(!done && text.contains("Installed."), "{text}");
    assert_eq!(m.ran(), ["sudo pacman", tools]);
    write(&git, &works);
    for place in [".local/bin/hyq", "stubs/hyq"] {
        m.lacks(&none);
        program(&m.home.join(place), "true");
        let (text, done) = m.install_with(&hyq);
        assert!(done && !text.contains("no terminal"), "{text}");
        assert!(m.ran().is_empty());
        fs::remove_file(m.home.join(place)).unwrap();
    }
}

#[test]
fn packages_that_fail_end_it_unless_it_is_told_to_do_without() {
    let m = Machine::new("refused-by-pacman");
    m.lacks(&["librsvg"]);
    write(&m.home.join("no-packages"), "");
    let (text, done) = m.install();
    assert!(!done && !text.contains("Installed"), "{text}");
    assert_eq!(
        m.ran(),
        ["sudo pacman", "pacman -S --needed --noconfirm librsvg"]
    );
    assert!(m.install_with(&["--no-packages"]).1);
    assert_eq!(m.ran()[0], "cargo xiq");
    assert!(!m.install_with(&["--no-package"]).1, "a slip of the pen");
    assert!(m.ran().is_empty());
}

/// Its driver comes with a kernel module, so it is not picked for anybody.
#[test]
fn an_nvidia_card_without_a_driver_is_pointed_out() {
    let m = Machine::new("nvidia");
    m.card(0, "0x10de");
    assert!(!m.install().0.contains("NVIDIA"), "it has one");
    m.lacks(&["nvidia-utils", "vulkan-nouveau"]);
    let (text, done) = m.install();
    assert!(done && text.contains("NVIDIA card has no"), "{text}");
}

#[test]
fn a_fresh_rustup_gets_its_toolchain() {
    let m = Machine::new("rustup");
    let (cargo, kept) = (m.home.join(".cargo/bin/cargo"), m.home.join("kept"));
    fs::rename(&cargo, &kept).unwrap();
    program(&cargo, "exit 1");
    let rustup = format!(
        "[ \"$*\" = \"default stable\" ] && mv {} {}",
        kept.display(),
        cargo.display()
    );
    program(&m.home.join("stubs/rustup"), &rustup);
    let (text, done) = m.install();
    assert!(done, "{text}");
    assert_eq!(m.ran()[0], "cargo xiq");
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
