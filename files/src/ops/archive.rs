//! Archives, read and written by `bsdtar`, with `7z` for what that one can't decrypt or name.
//!
//! What comes out is unpacked into a folder of its own first and moved from there like anything
//! else, so an archive overwrites nothing without a question.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::Kind;
use super::copy::{names_in, parent_of, plain_name};
use super::job::Job;

/// One thing in an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Where it is in the archive: names only, no `./` in front.
    pub path: PathBuf,
    /// As the archive has it: what [`read_member`] and [`super::Op::Extract`] are given.
    pub name: PathBuf,
    pub kind: Kind,
    pub len: u64,
    /// Nanoseconds since 1970, to the minute at best. 0 where the archive doesn't say.
    pub modified: i64,
    pub mode: u16,
}

fn bsdtar() -> Command {
    let mut command = Command::new("bsdtar");
    // names as they are and months in English; nothing to ask a question on
    command.env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    command
}

fn seven(verb: &str, passphrase: Option<&OsStr>) -> Command {
    let mut command = Command::new("7z");
    // no wildcards in names, and never a question
    command.env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    command.arg(verb).arg("-spd");
    // the empty one, or it asks; a real one is typed to it, see `spawn`
    if passphrase.is_none() {
        command.arg("-p");
    }
    command
}

/// `bsdtar`, to read an archive with.
fn reader(passphrase: Option<&OsStr>) -> Command {
    let mut command = bsdtar();
    // never none, or it asks on the terminal; a real one is typed to it, see `spawn`
    if passphrase.is_none() {
        command.args(["--passphrase", "-"]);
    }
    command
}

/// The longest passphrase `bsdtar` reads whole.
const PASSPHRASE: usize = 1023;

/// Starts `command`, typing it `passphrase` where it asks for one: an argument could be read by
/// every user of the machine.
fn spawn(command: &mut Command, passphrase: Option<&OsStr>) -> io::Result<Child> {
    if let Some(passphrase) = passphrase {
        let bytes = passphrase.as_bytes();
        if bytes.len() > PASSPHRASE || bytes.iter().any(|&b| b == b'\n' || b == b'\r') {
            return Err(io::Error::other("a passphrase is one line of at most 1023 bytes"));
        }
        command.stdin(Stdio::piped());
        // with a terminal the helper would ask there and not read what it is given
        // SAFETY: between fork and exec this makes one system call and nothing else.
        unsafe {
            command.pre_exec(|| Ok(rustix::process::setsid().map(drop)?));
        }
    }
    #[cfg(test)]
    tests::STARTED.lock().unwrap().push(command.get_args().map(OsStr::to_owned).collect());
    let mut child = command.spawn().map_err(|error| missing(command, error))?;
    if let (Some(passphrase), Some(mut stdin)) = (passphrase, child.stdin.take()) {
        // one that needs none may be gone already
        let _ = stdin.write_all(&[passphrase.as_bytes(), b"\n"].concat());
    }
    Ok(child)
}

fn missing(command: &Command, error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        let name = command.get_program().to_string_lossy();
        io::Error::other(format!("{name} is not installed"))
    } else {
        error
    }
}

/// What the last line of a failed run said.
fn said(errors: &[u8]) -> io::Error {
    // what `bsdtar` asked before it failed is no part of why
    let text = String::from_utf8_lossy(errors).replace("Enter passphrase:", "");
    // why comes before what followed from it
    let why = ["Wrong password", "encrypted", "assphrase", "unreadable filename"];
    let line = text
        .lines()
        .find(|line| why.iter().any(|why| line.contains(why)))
        .or_else(|| {
            text.lines().rfind(|line| line.starts_with("ERROR") && line.len() > "ERROR:".len())
        })
        .or_else(|| {
            text.lines().rfind(|line| !line.is_empty() && !line.starts_with("bsdtar: Error exit"))
        });
    io::Error::other(line.unwrap_or("the archive could not be read").to_owned())
}

/// Whether what `bsdtar` failed at is something `7z` may manage: it decrypts neither 7z nor rar,
/// and of a zip it gives up on a name that isn't UTF-8.
fn for_seven(archive: &Path, error: &io::Error) -> bool {
    let error = error.to_string();
    // of one whose listing is encrypted too, `bsdtar` only says that it found nothing
    let sealed = error.contains("encrypt") || error.contains("Not found in archive");
    error.contains("unreadable filename") || sealed && of_a_sealing_kind(archive)
}

fn of_a_sealing_kind(archive: &Path) -> bool {
    let mut magic = [0u8; 6];
    // a pipe would never answer
    fs::metadata(archive).is_ok_and(|meta| meta.is_file())
        && File::open(archive).and_then(|mut file| file.read_exact(&mut magic)).is_ok()
        && (magic == *b"7z\xbc\xaf\x27\x1c" || magic.starts_with(b"Rar!"))
}

fn output(mut command: Command, passphrase: Option<&OsStr>) -> io::Result<Vec<u8>> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = spawn(&mut command, passphrase)?.wait_with_output()?;
    if output.status.success() { Ok(output.stdout) } else { Err(said(&output.stderr)) }
}

/// What `archive` holds, with the folders it leaves out. Reads it through: not for the main
/// thread.
pub fn list_archive(archive: &Path, passphrase: Option<&OsStr>) -> io::Result<Vec<Member>> {
    let mut command = reader(passphrase);
    // owners by number: a name with a space in it would shift every field after it
    command.args(["--numeric-owner", "-tvf"]).arg(archive);
    let members = match output(command, passphrase) {
        Ok(text) => {
            let lines = text.split(|&b| b == b'\n').filter(|line| !line.is_empty());
            let unread = || io::Error::other("bsdtar listed something that can't be read");
            let now = seconds(SystemTime::now());
            lines
                .map(|line| member(line, now).ok_or_else(unread))
                // the top itself and what climbs out have no place in it
                .filter(|member| !member.as_ref().is_ok_and(|m| m.path.as_os_str().is_empty()))
                .collect::<io::Result<Vec<_>>>()?
        }
        Err(error) if for_seven(archive, &error) => {
            let mut command = seven("l", passphrase);
            command.args(["-ba", "-slt"]).arg(archive);
            seven_members(&output(command, passphrase)?)
        }
        Err(error) => return Err(error),
    };
    Ok(whole(members))
}

/// The first `limit` bytes of the file `name` in `archive`, without unpacking the rest.
pub fn read_member(
    archive: &Path,
    name: &Path,
    passphrase: Option<&OsStr>,
    limit: usize,
) -> io::Result<Vec<u8>> {
    let mut command = reader(passphrase);
    // stops at the first thing of that name
    command.arg("-xOqf").arg(archive).arg("--").arg(literal(name));
    let error = match start_of(command, passphrase, limit) {
        Ok(bytes) => return Ok(bytes),
        Err(error) => error,
    };
    if !for_seven(archive, &error) {
        return Err(error);
    }
    let mut command = seven("x", passphrase);
    command.arg("-so").arg(archive).arg("--").arg(name);
    let bytes = start_of(command, passphrase, limit)?;
    // `7z` writes nothing and is content for a name that isn't there
    if bytes.is_empty() && !list_archive(archive, passphrase)?.iter().any(|m| m.name == name) {
        return Err(error);
    }
    Ok(bytes)
}

/// The first `limit` bytes `command` writes; it is stopped once they are there.
fn start_of(mut command: Command, passphrase: Option<&OsStr>, limit: usize) -> io::Result<Vec<u8>> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn(&mut command, passphrase)?;
    let (out, errors) = (child.stdout.take(), child.stderr.take());
    // both are drained at once, or one full pipe stops the other
    let errors = std::thread::spawn(move || drain(errors));
    let mut bytes = Vec::new();
    let read = out.map_or(Ok(0), |out| out.take(limit as u64).read_to_end(&mut bytes));
    let enough = bytes.len() >= limit;
    if enough || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    read?;
    if enough || status.success() { Ok(bytes) } else { Err(said(&errors)) }
}

fn drain(pipe: Option<impl Read>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut bytes);
    }
    bytes
}

/// A member's path as names only. None for the top itself and for what climbs out.
fn clean(name: &Path) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::ParentDir => return None,
            _ => {}
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Each path once, the last of its name, and after the folders it is in.
fn whole(members: Vec<Member>) -> Vec<Member> {
    let mut at: HashMap<PathBuf, usize> = HashMap::new();
    let mut all: Vec<Member> = Vec::with_capacity(members.len());
    let mut listed = HashMap::new();
    for member in members {
        listed.insert(member.path.clone(), member);
    }
    let mut order: Vec<&PathBuf> = listed.keys().collect();
    order.sort();
    for path in order {
        let member = &listed[path];
        let mut above: Vec<&Path> = member.name.ancestors().skip(1).collect();
        above.reverse();
        for name in above {
            let Some(folder) = clean(name) else { continue };
            if !listed.contains_key(&folder) && !at.contains_key(&folder) {
                at.insert(folder.clone(), all.len());
                let (path, name) = (folder, name.to_owned());
                let kind = Kind::Folder;
                all.push(Member { path, name, kind, len: 0, modified: 0, mode: 0o755 });
            }
        }
        all.push(member.clone());
    }
    all
}

fn seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64)
}

/// Seconds since 1970 of a local time. `month` counts from 0.
fn local(year: i32, month: i32, day: i32, hour: i32, minute: i32) -> i64 {
    // SAFETY: an all-zero `tm` is a valid one to fill in.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    (tm.tm_year, tm.tm_mon, tm.tm_mday) = (year - 1900, month, day);
    (tm.tm_hour, tm.tm_min, tm.tm_isdst) = (hour, minute, -1);
    // SAFETY: the pointer is to a live `tm`.
    unsafe { libc::mktime(&mut tm) }
}

fn number<T: std::str::FromStr>(text: &[u8]) -> Option<T> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

/// "Dec", "30" and "12:34" or "2025", as `ls` writes a time: the year is left out of one within
/// half a year of `now`.
fn listed_time(month: &[u8], day: &[u8], rest: &[u8], now: i64) -> Option<i64> {
    const MONTHS: &[u8] = b"JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = MONTHS.chunks(3).position(|m| m == month)? as i32;
    let day = number(day)?;
    let Some(colon) = rest.iter().position(|&b| b == b':') else {
        return Some(local(number(rest)?, month, day, 0, 0));
    };
    let (hour, minute) = (number(&rest[..colon])?, number(&rest[colon + 1..])?);
    let year = 1970 + (now / 31_556_952) as i32;
    [year - 1, year, year + 1]
        .map(|year| local(year, month, day, hour, minute))
        .into_iter()
        .min_by_key(|time| (time - now).abs())
}

/// `rwsr-xr-t`, as the nine letters after the kind.
fn mode_of(letters: &[u8]) -> u16 {
    let mut mode = 0;
    for (at, &letter) in letters.iter().take(9).enumerate() {
        if matches!(letter, b'r' | b'w' | b'x' | b's' | b't') {
            mode |= 0o400 >> at;
        }
        if matches!(letter, b's' | b'S' | b't' | b'T') {
            mode |= 0o4000 >> (at / 3);
        }
    }
    mode
}

/// `-rw-r--r--  0 user group     12 Dec 30 12:34 a name -> its target`
fn member(line: &[u8], now: i64) -> Option<Member> {
    let mut rest = line;
    let mut fields: [&[u8]; 8] = [b""; 8];
    for field in &mut fields {
        rest = rest.trim_ascii_start();
        let end = rest.iter().position(|&b| b == b' ')?;
        (*field, rest) = rest.split_at(end);
    }
    let kind = match fields[0].first()? {
        b'd' => Kind::Folder,
        b'-' | b'h' => Kind::File,
        b'l' => Kind::Link,
        _ => Kind::Other,
    };
    let mut name = rest.get(1..)?;
    // "a -> where it points", and of a second name for a file "b link to a"
    let tail: Option<&[u8]> = match fields[0].first()? {
        b'l' => Some(b" -> "),
        b'h' => Some(b" link to "),
        _ => None,
    };
    if let Some(tail) = tail
        && let Some(at) = name.windows(tail.len()).position(|w| w == tail)
    {
        name = &name[..at];
    }
    // a device has "1,3" where the size is
    let len = match fields[0].first()? {
        b'b' | b'c' => 0,
        _ => number(fields[4])?,
    };
    let name = PathBuf::from(OsString::from_vec(unescape(name)));
    let path = clean(&name).unwrap_or_default();
    let modified = listed_time(fields[5], fields[6], fields[7], now)?.saturating_mul(1_000_000_000);
    Some(Member { path, name, kind, len, modified, mode: mode_of(&fields[0][1..]) })
}

/// The blocks of `7z l -slt`.
fn seven_members(text: &[u8]) -> Vec<Member> {
    let mut members = Vec::new();
    let mut lines = text.split(|&b| b == b'\n').peekable();
    while lines.peek().is_some() {
        let block: HashMap<&[u8], &[u8]> = lines
            .by_ref()
            .take_while(|line| !line.is_empty())
            .filter_map(|line| {
                let at = line.windows(3).position(|w| w == b" = ")?;
                Some((&line[..at], &line[at + 3..]))
            })
            .collect();
        let Some(&name) = block.get(&b"Path"[..]) else { continue };
        let name = PathBuf::from(OsStr::from_bytes(name));
        let Some(path) = clean(&name) else { continue };
        // "D drwxr-xr-x", the second half only from a unix
        let attributes = block.get(&b"Attributes"[..]).copied().unwrap_or_default();
        let letters = attributes.rsplit(|&b| b == b' ').next().filter(|l| l.len() == 10);
        let kind = if attributes.starts_with(b"D") {
            Kind::Folder
        } else if letters.is_some_and(|l| l[0] == b'l') {
            Kind::Link
        } else {
            Kind::File
        };
        let mode = match letters {
            Some(letters) => mode_of(&letters[1..]),
            None if kind == Kind::Folder => 0o755,
            None => 0o644,
        };
        let len = block.get(&b"Size"[..]).and_then(|size| number(size)).unwrap_or(0);
        // "2026-12-30 12:32:44.7299713"
        let part = |from: usize, to: usize| {
            block.get(&b"Modified"[..]).and_then(|time| number::<i32>(time.get(from..to)?))
        };
        let modified = match (part(0, 4), part(5, 7), part(8, 10), part(11, 13), part(14, 16)) {
            (Some(year), Some(month), Some(day), Some(hour), Some(minute)) => {
                local(year, month - 1, day, hour, minute).saturating_mul(1_000_000_000)
            }
            _ => 0,
        };
        members.push(Member { path, name, kind, len, modified, mode });
    }
    members
}

/// The endings `bsdtar` can write: anything else it would quietly make a plain tar.
const ENDINGS: [&str; 12] = [
    ".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tar.xz", ".txz", ".tar.zst", ".tzst", ".zip",
    ".7z", ".cpio",
];

/// `bsdtar` writes what can't be shown as `\n` or `\ooo`.
fn unescape(name: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len());
    let mut rest = name;
    while let Some((&first, mut tail)) = rest.split_first() {
        if first == b'\\' {
            let octal = tail.get(..3).filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)));
            if let Some(d) = octal {
                out.push((d[0] - b'0') << 6 | (d[1] - b'0') << 3 | (d[2] - b'0'));
                rest = &tail[3..];
                continue;
            }
            let plain = tail.first().and_then(|b| match b {
                b'n' => Some(b'\n'),
                b't' => Some(b'\t'),
                b'r' => Some(b'\r'),
                b'\\' => Some(b'\\'),
                _ => None,
            });
            if let Some(byte) = plain {
                out.push(byte);
                tail = &tail[1..];
                rest = tail;
                continue;
            }
        }
        out.push(first);
        rest = tail;
    }
    out
}

/// A member's name as a pattern that means only itself.
fn literal(name: &Path) -> OsString {
    let mut out = Vec::new();
    let bytes = name.as_os_str().as_bytes();
    for (at, &byte) in bytes.iter().enumerate() {
        // "^" first and "$" last tie a pattern to the ends of the name
        let anchor = (byte == b'^' && at == 0) || (byte == b'$' && at + 1 == bytes.len());
        if anchor || b"*?[\\".contains(&byte) {
            out.push(b'\\');
        }
        out.push(byte);
    }
    OsString::from_vec(out)
}

/// A name `bsdtar` would take for an option or an archive to include.
fn operand(name: &OsStr) -> OsString {
    if matches!(name.as_bytes().first(), Some(b'-' | b'@')) {
        Path::new(".").join(name).into_os_string()
    } else {
        name.to_owned()
    }
}

/// A name nothing has beside `target`, ending as it does: `bsdtar` picks the format by that.
fn passing(folder: &Path, suffix: &OsStr) -> PathBuf {
    // each name is handed out once, or two jobs that both find it free would share it
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    loop {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let mut name = OsString::from(format!(".files-part-{}-{number}-", std::process::id()));
        name.push(suffix);
        let path = folder.join(name);
        if fs::symlink_metadata(&path).is_err() {
            return path;
        }
    }
}

impl Job<'_> {
    /// Runs `command` to its end, or until the job is cancelled.
    fn helper(&mut self, mut command: Command, passphrase: Option<&OsStr>) -> io::Result<()> {
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = spawn(&mut command, passphrase)?;
        let pipe = child.stderr.take();
        let reader = std::thread::spawn(move || drain(pipe));
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if self.control.is_cancelled() {
                child.kill()?;
                child.wait()?;
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.tick();
            std::thread::sleep(Duration::from_millis(10));
        };
        let errors = reader.join().unwrap_or_default();
        if status.success() { Ok(()) } else { Err(said(&errors)) }
    }

    pub(super) fn extract(
        &mut self,
        archive: &Path,
        into: &Path,
        only: &[PathBuf],
        passphrase: Option<&OsStr>,
    ) {
        self.record.label("extraction", 1);
        self.progress.items_total += 1;
        self.at(archive);
        let unpacked = passing(into, OsStr::new("unpacked"));
        let done = self.attempt(archive, |job| {
            fs::create_dir(&unpacked)?;
            let mut command = reader(passphrase);
            command.arg("-xf").arg(archive).arg("-C").arg(&unpacked);
            // past "--" a member called "-P" is a name, not an option
            command.arg("--").args(only.iter().map(|name| literal(name)));
            let mut result = job.helper(command, passphrase);
            let sealed = result.as_ref().is_err_and(|error| for_seven(archive, error));
            if sealed && !job.control.is_cancelled() {
                // whatever the first try left would be in the way of the second
                discard(&unpacked);
                fs::create_dir(&unpacked)?;
                let mut output = OsString::from("-o");
                output.push(&unpacked);
                let mut command = seven("x", passphrase);
                command.arg("-y").arg(output).arg(archive).arg("--").args(only);
                let first = result;
                result = job.helper(command, passphrase);
                // `7z` is content with a name that isn't there
                let there = |name: &PathBuf| {
                    clean(name)
                        .is_some_and(|name| fs::symlink_metadata(unpacked.join(name)).is_ok())
                };
                if result.is_ok() && !only.iter().all(there) {
                    result = first;
                }
            }
            if result.is_err() {
                discard(&unpacked);
            }
            result
        });
        if done.is_some() {
            let mark = self.record.len();
            self.attempt(&unpacked, |job| {
                // what was picked out of one folder arrives without the way to it
                let root =
                    common_folder(only).map_or(unpacked.clone(), |in_it| unpacked.join(in_it));
                // a link on the way must not lead to what was never in the archive
                if !fs::canonicalize(&root)?.starts_with(fs::canonicalize(&unpacked)?) {
                    return Err(io::Error::other("the way there is a link that leads out"));
                }
                let names = names_in(&root)?;
                match &names[..] {
                    [] => {}
                    // several out of the whole go into a folder named after the archive
                    [_, _, ..] if only.is_empty() => {
                        let target = into.join(bare_name(archive));
                        job.move_item(&unpacked, &target);
                    }
                    names => {
                        for name in names {
                            job.move_item(&root.join(name), &into.join(name));
                        }
                    }
                }
                Ok(())
            });
            self.record.moved_become_created(mark, &unpacked);
            discard(&unpacked);
        }
        self.progress.items_done += 1;
    }

    pub(super) fn compress(&mut self, sources: &[PathBuf], archive: &Path) {
        self.record.label("archive", sources.len());
        self.progress.items_total += 1;
        self.at(archive);
        let Some(name) = plain_name(archive) else {
            return self.fail(archive, "not a name a file can have");
        };
        if let Some(bad) = sources.iter().find(|source| plain_name(source).is_none()) {
            return self.fail(bad, "this can't be put in an archive");
        }
        let named_in_text = [".zip", ".7z"].iter().any(|e| name.as_bytes().ends_with(e.as_bytes()));
        if named_in_text && let Some(bad) = sources.iter().find_map(|source| not_text(source)) {
            return self.fail(&bad, "this name isn't UTF-8: only a tar or cpio keeps it");
        }
        if !ENDINGS.iter().any(|ending| name.as_bytes().ends_with(ending.as_bytes())) {
            let message = format!("no archive can be made with this ending: {}", ENDINGS.join(" "));
            return self.fail(archive, message);
        }
        // each goes in under its own name, so two of the same would be one
        let mut names = HashSet::new();
        if let Some(twice) = sources.iter().find(|source| !names.insert(source.file_name())) {
            return self.fail(twice, "two of these have the same name");
        }
        let part = passing(parent_of(archive), name);
        let done = self.attempt(archive, |job| {
            let mut command = bsdtar();
            command.arg("-a").arg("-cf").arg(&part);
            for source in sources {
                command.arg("-C").arg(parent_of(source));
                command.arg(operand(source.file_name().unwrap_or_default()));
            }
            let result = job.helper(command, None);
            if result.is_err() {
                let _ = fs::remove_file(&part);
            }
            result
        });
        if done.is_some() {
            let mark = self.record.len();
            self.move_item(&part, archive);
            self.record.moved_become_created(mark, &part);
            let _ = fs::remove_file(&part);
        }
        self.progress.items_done += 1;
    }
}

/// The deepest folder all of `only` are in.
fn common_folder(only: &[PathBuf]) -> Option<PathBuf> {
    let mut folders = only.iter().map(|name| Some(clean(name)?.parent()?.to_owned()));
    let first = folders.next()??;
    folders.try_fold(first, |common, folder| {
        let folder = folder?;
        let same = common.components().zip(folder.components()).take_while(|(a, b)| a == b);
        Some(same.map(|(part, _)| part).collect())
    })
}

/// The first name at `source` or under it that isn't UTF-8. Links are not followed.
fn not_text(source: &Path) -> Option<PathBuf> {
    if source.file_name().is_some_and(|name| name.to_str().is_none()) {
        return Some(source.to_owned());
    }
    if !fs::symlink_metadata(source).is_ok_and(|meta| meta.is_dir()) {
        return None;
    }
    fs::read_dir(source).ok()?.flatten().find_map(|entry| not_text(&entry.path()))
}

/// Removes the folder an archive was unpacked into, whatever permissions came with it.
fn discard(folder: &Path) {
    fn open_up(folder: &Path) {
        let Ok(meta) = fs::symlink_metadata(folder) else { return };
        if meta.is_dir() {
            let _ = fs::set_permissions(folder, Permissions::from_mode(meta.mode() | 0o700));
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                open_up(&entry.path());
            }
        }
    }
    open_up(folder);
    let _ = fs::remove_dir_all(folder);
}

/// `photos.tar.gz` without all that says it is an archive.
fn bare_name(archive: &Path) -> OsString {
    let name = archive.file_stem().unwrap_or(OsStr::new("archive"));
    let path = Path::new(name);
    match path.extension() {
        Some(extension) if extension == "tar" => path.file_stem().unwrap_or(name).to_owned(),
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Control, Dirs, Op, run};
    use std::sync::Mutex;

    /// The arguments of every helper the tests of this crate's library start.
    pub(super) static STARTED: Mutex<Vec<Vec<OsString>>> = Mutex::new(Vec::new());

    #[test]
    fn two_jobs_are_never_given_the_same_passing_name() {
        let folder = Path::new("/nowhere");
        let unpacked = OsStr::new("unpacked");
        assert_ne!(passing(folder, unpacked), passing(folder, unpacked));
    }

    #[test]
    fn a_listing_line_gives_the_name_as_it_is() {
        let line = b"lrwxr-xr-x  0 a b      0 Dec 30  2025 two  spaces\\n\\303\\266 -> to";
        let member = member(line, 0).unwrap();
        assert_eq!(member.path.as_os_str().as_bytes(), "two  spaces\n\u{f6}".as_bytes());
        assert_eq!((member.kind, member.len), (Kind::Link, 0));
        assert_eq!(member.modified, local(2025, 11, 30, 0, 0) * 1_000_000_000);
        assert_eq!(member.mode, 0o755);
    }

    #[test]
    fn a_device_and_a_second_name_are_read_too() {
        let device = member(b"crw-rw-rw-  0 0 0   1,3 Dec 30 12:34 dev/null", 0).unwrap();
        assert_eq!((device.path, device.len), (PathBuf::from("dev/null"), 0));
        let second = member(b"hrw-r--r--  0 0 0     0 Dec 30 12:34 b link to a", 0).unwrap();
        assert_eq!((second.path, second.kind), (PathBuf::from("b"), Kind::File));
    }

    /// A time without a year is the one nearest to today, also over the turn of the year.
    #[test]
    fn a_time_without_a_year_is_the_nearest_one() {
        let now = local(2027, 0, 2, 12, 0);
        assert_eq!(listed_time(b"Dec", b"30", b"12:34", now), Some(local(2026, 11, 30, 12, 34)));
        assert_eq!(listed_time(b"Feb", b"1", b"00:00", now), Some(local(2027, 1, 1, 0, 0)));
        assert_eq!(mode_of(b"rwsr-S--T"), 0o7740);
    }

    #[test]
    fn folders_an_archive_leaves_out_are_listed_before_what_is_in_them() {
        let file = |name: &str, len| {
            let (name, path) = (PathBuf::from(name), clean(Path::new(name)).unwrap());
            Member { path, name, kind: Kind::File, len, modified: 0, mode: 0 }
        };
        let all = whole(vec![file("./b/c/d", 1), file("a", 1), file("./b/c/d", 2)]);
        let seen: Vec<_> = all
            .iter()
            .map(|m| (m.path.to_str().unwrap(), m.name.to_str().unwrap(), m.len))
            .collect();
        assert_eq!(
            seen,
            [("a", "a", 1), ("b", "./b", 0), ("b/c", "./b/c", 0), ("b/c/d", "./b/c/d", 2)]
        );
        assert_eq!(clean(Path::new("a/../../x")), None);
    }

    #[test]
    fn names_are_passed_on_as_names() {
        assert_eq!(literal(Path::new("a*[1]?")), OsString::from("a\\*\\[1]\\?"));
        assert_eq!(operand(OsStr::new("@x")), OsString::from("./@x"));
        assert_eq!(operand(OsStr::new("x@")), OsString::from("x@"));
    }

    #[test]
    fn a_passphrase_is_in_no_argument() {
        if Command::new("7z").arg("i").output().is_err() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-passphrase");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("d")).unwrap();
        fs::write(root.join("d/f"), "hidden").unwrap();
        let secret = "open sesame";
        // a zip is read by `bsdtar`, a 7z by `7z`
        for (archive, header) in [("a.zip", None), ("a.7z", Some("-mhe=on"))] {
            let made = Command::new("7z")
                .current_dir(&root)
                .arg("a")
                .arg(format!("-p{secret}"))
                .args(header)
                .args([archive, "d"])
                .output()
                .unwrap();
            assert!(made.status.success());
            let archive = root.join(archive);
            let key = Some(OsStr::new(secret));
            let listed = list_archive(&archive, key).unwrap();
            let file = &listed.iter().find(|m| m.kind == Kind::File).unwrap().name;
            assert_eq!(read_member(&archive, file, key, 100).unwrap(), b"hidden");
            let wrong = read_member(&archive, file, Some(OsStr::new("open")), 100).unwrap_err();
            assert!(!wrong.to_string().contains("Enter pass"), "{wrong}");
            let into = root.join(format!("out{}", header.unwrap_or_default()));
            fs::create_dir(&into).unwrap();
            let dirs = Dirs { data: root.join("data"), mounts: Vec::new() };
            let passphrase = key.map(OsStr::to_owned);
            let op = Op::Extract { archive, into: into.clone(), only: Vec::new(), passphrase };
            let done = run(op, &dirs, &Control::default(), |_| {});
            assert!(done.failed.is_empty(), "{:?}", done.failed);
            assert_eq!(fs::read(into.join("d/f")).unwrap(), b"hidden");
        }
        let started = STARTED.lock().unwrap();
        assert!(started.len() >= 8);
        let told = |argument: &OsString| {
            argument.as_bytes().windows(secret.len()).any(|at| at == secret.as_bytes())
        };
        assert!(!started.iter().flatten().any(told), "{started:?}");
        let _ = fs::remove_dir_all(&root);
    }
}
