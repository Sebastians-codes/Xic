//! The build script of files, pulse, copies and shots. Puts the version of the sources into
//! the binary: what `source-version.sh` says, which `install-built.sh`
//! compares with.

use std::process::Command;

const SCRIPT: &str = "../scripts/source-version.sh";

fn said(command: &mut Command) -> Option<String> {
    let output = command.output().ok().filter(|o| o.status.success())?;
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

fn main() {
    let name = std::env::var("CARGO_PKG_NAME").unwrap();
    let script = |more: &[&str]| said(Command::new("sh").args([SCRIPT, &name]).args(more));
    let version = script(&[]).unwrap_or_else(|| "unknown".to_owned());
    println!("cargo::rustc-env=SOURCE_VERSION={version}");
    // Anything that can change it: what it is built from, and a commit or
    // checkout.
    println!("cargo::rerun-if-changed={SCRIPT}");
    for path in script(&["--paths"]).unwrap_or_default().lines() {
        // One that is not there would run this again every time.
        let here = format!("../{path}");
        if std::path::Path::new(&here).exists() {
            println!("cargo::rerun-if-changed={here}");
        }
    }
    let log = said(Command::new("git").args(["rev-parse", "--git-path", "logs/HEAD"]));
    if let Some(log) = log {
        println!("cargo::rerun-if-changed={log}");
    }
}
