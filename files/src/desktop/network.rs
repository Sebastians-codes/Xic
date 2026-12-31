//! Network places (`sftp://`, `smb://` and what else gvfs knows), mounted by `gio`
//! as folders like any other. Connecting waits on the network and on answers: call
//! it off the main thread.

use super::Dirs;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// What `gio` wants to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Its words, the lines before the prompt too: a new host's key, say.
    pub text: String,
    /// A password: show none of it.
    pub secret: bool,
}

/// A mounted network folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    pub path: PathBuf,
}

/// The network folders mounted now: gvfs shows each in `gvfs_folder`, which is
/// `$XDG_RUNTIME_DIR/gvfs`.
pub fn shares(gvfs_folder: &Path) -> Vec<Share> {
    let mut out: Vec<Share> = std::fs::read_dir(gvfs_folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| Share { name: share_name(&e.file_name()), path: e.path() })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// `sftp:host=x,user=y` as `y@x (sftp)`.
fn share_name(folder: &OsStr) -> String {
    let text = folder.to_string_lossy();
    let Some((kind, rest)) = text.split_once(':') else { return text.into_owned() };
    let get = |key: &str| rest.split(',').find_map(|p| p.strip_prefix(key)?.strip_prefix('='));
    let Some(host) = get("host").or_else(|| get("server")) else { return text.into_owned() };
    let mut name = String::new();
    if let Some(user) = get("user") {
        name = format!("{user}@");
    }
    name.push_str(host);
    if let Some(share) = get("share") {
        name = format!("{share} on {name}");
    }
    format!("{name} ({})", kind.trim_end_matches("-share"))
}

fn gio(dirs: &Dirs) -> io::Result<Vec<OsString>> {
    let program = dirs
        .which("gio")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "gio is not installed"))?;
    Ok(vec![program.into_os_string()])
}

/// Mounts `address` and gives the folder it is at. `ask` answers what has to be
/// known; no answer from it, or `cancel` set, gives up.
pub fn connect(
    dirs: &Dirs,
    address: &str,
    ask: impl FnMut(Question) -> Option<String>,
    cancel: &AtomicBool,
) -> io::Result<PathBuf> {
    connect_with(&gio(dirs)?, address, ask, cancel)
}

pub fn disconnect(dirs: &Dirs, path: &Path) -> io::Result<()> {
    let out = command(&gio(dirs)?).args(["mount", "-u"]).arg(path).stdin(Stdio::null()).output()?;
    if out.status.success() { Ok(()) } else { Err(failed(&out.stderr)) }
}

fn command(gio: &[OsString]) -> Command {
    let mut c = Command::new(&gio[0]);
    // the prompts are read, so they must be in the language we know
    c.args(&gio[1..]).env("LC_ALL", "C.UTF-8");
    c
}

fn failed(stderr: &[u8]) -> io::Error {
    io::Error::other(String::from_utf8_lossy(stderr).trim().to_string())
}

fn connect_with(
    gio: &[OsString],
    address: &str,
    mut ask: impl FnMut(Question) -> Option<String>,
    cancel: &AtomicBool,
) -> io::Result<PathBuf> {
    // an address can't start with `-`: gio would take it for an option
    if !address.contains("://") || address.starts_with('-') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not an address, as sftp://host"));
    }
    let mut child = command(gio)
        .args(["mount", address])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().expect("piped");
    let mut output = child.stdout.take().expect("piped");
    let mut said = Vec::new();
    let mut chunk = [0; 512];
    let gave_up = loop {
        let mut ready = [rustix::event::PollFd::new(&output, rustix::event::PollFlags::IN)];
        let wait = rustix::event::Timespec { tv_sec: 0, tv_nsec: 100_000_000 };
        let polled = rustix::event::poll(&mut ready, Some(&wait));
        if cancel.load(Ordering::Relaxed) {
            break true;
        }
        match polled {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        let n = output.read(&mut chunk)?;
        if n == 0 {
            break false;
        }
        said.extend_from_slice(&chunk[..n]);
        // a line that ends in a colon and waits is a question
        if said.ends_with(b": ") {
            let text = String::from_utf8_lossy(&said).trim_end().to_string();
            let secret = text.lines().last().is_some_and(|l| l.starts_with("Password"));
            let Some(answer) = ask(Question { text, secret }) else { break true };
            said.clear();
            input.write_all(answer.as_bytes())?;
            input.write_all(b"\n")?;
        }
    };
    if gave_up {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(io::ErrorKind::Interrupted, "given up"));
    }
    drop(input);
    let out = child.wait_with_output()?;
    // that it is mounted already is as good
    if !out.status.success() && !String::from_utf8_lossy(&out.stderr).contains("already mounted") {
        return Err(failed(&out.stderr));
    }
    let info = command(gio).args(["info", address]).stdin(Stdio::null()).output()?;
    info.stdout
        .split(|&b| b == b'\n')
        .find_map(|l| l.strip_prefix(b"local path: "))
        .map(|p| PathBuf::from(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(p)))
        .ok_or_else(|| io::Error::other("mounted, but gio shows no folder for it"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    #[test]
    fn mounted_folders_have_readable_names() {
        let f = Folder::new();
        for d in ["gvfs/sftp:host=nas,user=me", "gvfs/smb-share:server=box,share=films", "gvfs/odd"]
        {
            std::fs::create_dir_all(f.0.join(d)).unwrap();
        }
        let names: Vec<_> = shares(&f.0.join("gvfs")).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["films on box (smb)", "me@nas (sftp)", "odd"]);
    }

    fn fake(f: &Folder, script: &str) -> Vec<OsString> {
        let script = f.write("gio.sh", script);
        vec!["/bin/sh".into(), script.into()]
    }

    #[test]
    fn questions_are_answered_until_it_is_mounted() {
        let f = Folder::new();
        let gio = fake(
            &f,
            "if [ \"$1\" = info ]; then echo 'local path: /run/g/sftp:host=h'; exit; fi\n\
             printf 'Enter password for h\\nPassword: '\nread p\n[ \"$p\" = secret ]",
        );
        let mut asked = Vec::new();
        let answer = |q: Question| {
            asked.push(q);
            Some("secret".into())
        };
        let path = connect_with(&gio, "sftp://h", answer, &AtomicBool::new(false)).unwrap();
        assert_eq!(path, Path::new("/run/g/sftp:host=h"));
        assert_eq!(asked[0].text, "Enter password for h\nPassword:");
        assert!(asked[0].secret);
    }

    #[test]
    fn no_answer_gives_up_and_only_addresses_are_taken() {
        let f = Folder::new();
        let gio = fake(&f, "printf 'User: '\nread u");
        let no = AtomicBool::new(false);
        let e = connect_with(&gio, "sftp://h", |_| None, &no).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        let e = connect_with(&gio, "-u", |_| None, &no).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }
}
