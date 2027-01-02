//! A repo with our scripts, to install from.

use super::*;

pub fn git(repo: &Path, arguments: &[&str]) {
    let mut command = Command::new("git");
    command.arg("-C").arg(repo);
    command.args([
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "-c",
        "commit.gpgsign=false",
    ]);
    let (_, done) = said(command.args(arguments));
    assert!(done, "git {arguments:?}");
}

/// A repo of its own with our scripts and something for each program.
pub fn checkout(name: &str) -> Scratch {
    let root = fresh(name);
    for script in [
        "source-version.sh",
        "install-built.sh",
        "xic-back.sh",
        "xic-cap.sh",
    ] {
        let text = fs::read_to_string(repo().join("scripts").join(script)).unwrap();
        write(&root.join("scripts").join(script), &text);
    }
    write(&root.join("xic/src/main.rs"), "one");
    write(&root.join("xic/protocols/a.xml"), "one");
    for name in ["xiq", "files", "pulse", "copies", "shots"] {
        write(&root.join(name).join("src/main.rs"), "one");
    }
    for name in ["files", "pulse", "copies", "shots"] {
        for file in [format!("{name}.desktop"), format!("{name}.svg")] {
            let file = Path::new(name).join("assets").join(file);
            let text = fs::read_to_string(repo().join(&file)).unwrap();
            write(&root.join(&file), &text);
        }
    }
    let kind = "shots/assets/shots.xml";
    let text = fs::read_to_string(repo().join(kind)).unwrap();
    write(&root.join(kind), &text);
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "one"]);
    root
}

pub fn version(root: &Path, of: &str) -> String {
    let script = root.join("scripts/source-version.sh");
    let (text, done) = said(Command::new("sh").arg(script).arg(of));
    assert!(done, "{text}");
    text
}

/// `scripts/install-built.sh` of `root` in `home`, whose stand-ins are all it
/// finds of `getcap` and `sudo`: whether it succeeded.
pub fn install(root: &Path, home: &Path, arguments: &[&str]) -> bool {
    let path = format!("{}:/usr/bin:/bin", home.join("stubs").display());
    let mut command = Command::new("sh");
    command.arg(root.join("scripts/install-built.sh"));
    command.args(arguments).env("HOME", home).env("PATH", path);
    said(&mut command).1
}
