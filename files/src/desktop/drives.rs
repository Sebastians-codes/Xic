//! Disks and their file systems: listed by `lsblk`, mounted and ejected by
//! `udisksctl`. Everything here waits on a program or a disk: call it off the main
//! thread.

use super::Dirs;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// The programs used, each as its words so a test can put its own in front.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub lsblk: Option<Vec<OsString>>,
    pub udisksctl: Option<Vec<OsString>>,
    pub eject: Option<Vec<OsString>>,
    /// Runs a program with no terminal to ask on, so a password is asked for by the
    /// desktop's own window and never written over ours.
    pub setsid: Option<PathBuf>,
}

impl Tools {
    pub fn find(dirs: &Dirs) -> Tools {
        let one = |name: &str| dirs.which(name).map(|p| vec![p.into_os_string()]);
        Tools {
            lsblk: one("lsblk"),
            udisksctl: one("udisksctl"),
            eject: one("eject"),
            setsid: dirs.which("setsid"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Internal,
    Removable,
    Optical,
}

/// One file system, or a locked one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// `/dev/sdb1`.
    pub device: PathBuf,
    /// The disk it is on, `/dev/sdb`.
    pub disk: PathBuf,
    /// Its label, else the disk's model, else its size.
    pub name: String,
    pub fstype: String,
    pub size: u64,
    pub mounted: Option<PathBuf>,
    pub kind: DriveKind,
    pub read_only: bool,
    /// Encrypted and not opened.
    pub locked: bool,
    /// The encrypted device this was opened from.
    pub lock: Option<PathBuf>,
}

/// How much room a file system has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub total: u64,
    /// What someone without special rights may still fill.
    pub available: u64,
}

#[derive(Debug)]
pub enum DriveError {
    /// The program is not installed.
    Missing(&'static str),
    /// Something still uses it.
    Busy,
    /// The user may not, or said no to the password.
    NotAllowed,
    Failed(String),
    Io(io::Error),
}

impl std::fmt::Display for DriveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DriveError::Missing(tool) => write!(f, "{tool} is not installed"),
            DriveError::Busy => f.write_str("it is in use: close what is open on it"),
            DriveError::NotAllowed => f.write_str("not allowed"),
            DriveError::Failed(why) => f.write_str(why),
            DriveError::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for DriveError {}

impl From<io::Error> for DriveError {
    fn from(e: io::Error) -> Self {
        DriveError::Io(e)
    }
}

/// The room on the file system `path` is on. Waits for as long as that file system
/// does, a network's too.
pub fn usage(path: &Path) -> io::Result<Usage> {
    let s = rustix::fs::statvfs(path)?;
    Ok(Usage {
        total: s.f_blocks.saturating_mul(s.f_frsize),
        available: s.f_bavail.saturating_mul(s.f_frsize),
    })
}

/// Every file system there is to show, in the order the system lists them.
pub fn list(tools: &Tools) -> Result<Vec<Volume>, DriveError> {
    let lsblk = tools.lsblk.as_ref().ok_or(DriveError::Missing("lsblk"))?;
    let columns = "NAME,PKNAME,TYPE,FSTYPE,LABEL,MODEL,SIZE,MOUNTPOINT,RM,HOTPLUG,RO,PARTTYPE,TRAN";
    let out = Command::new(&lsblk[0])
        .args(&lsblk[1..])
        .args(["-P", "-p", "-b", "-o", columns])
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        return Err(failure(&out.stderr));
    }
    Ok(volumes(&out.stdout))
}

/// Mounts and gives where.
pub fn mount(tools: &Tools, device: &Path) -> Result<PathBuf, DriveError> {
    udisks(tools, "mount", device, None)?;
    list(tools)?
        .into_iter()
        .find(|v| v.device == device)
        .and_then(|v| v.mounted)
        .ok_or_else(|| DriveError::Failed("mounted, but nowhere to be seen".into()))
}

pub fn unmount(tools: &Tools, device: &Path) -> Result<(), DriveError> {
    udisks(tools, "unmount", device, None)
}

/// Opens an encrypted volume; its file system is then in the list, to be mounted.
pub fn unlock(tools: &Tools, device: &Path, passphrase: &[u8]) -> Result<(), DriveError> {
    udisks(tools, "unlock", device, Some(passphrase))
}

/// Unmounts all that is on `disk`, locks what was opened on it and lets it go: a
/// disc is thrown out, another disk powered down so it can be pulled out.
pub fn eject(tools: &Tools, disk: &Path) -> Result<(), DriveError> {
    let mut locks: Vec<PathBuf> = Vec::new();
    for v in list(tools)? {
        if v.disk != disk {
            continue;
        }
        if v.mounted.is_some() {
            unmount(tools, &v.device)?;
        }
        if let Some(lock) = v.lock
            && !locks.contains(&lock)
        {
            locks.push(lock);
        }
    }
    for lock in locks {
        udisks(tools, "lock", &lock, None)?;
    }
    // a disc drive is named so, with a disc that holds files or not
    let optical = disk.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"sr"));
    if !optical {
        return udisks(tools, "power-off", disk, None);
    }
    let program = tools.eject.as_ref().ok_or(DriveError::Missing("eject"))?;
    let out =
        Command::new(&program[0]).args(&program[1..]).arg(disk).stdin(Stdio::null()).output()?;
    if out.status.success() { Ok(()) } else { Err(failure(&out.stderr)) }
}

fn udisks(
    tools: &Tools,
    verb: &str,
    device: &Path,
    passphrase: Option<&[u8]>,
) -> Result<(), DriveError> {
    let udisksctl = tools.udisksctl.as_ref().ok_or(DriveError::Missing("udisksctl"))?;
    let mut command = match &tools.setsid {
        Some(setsid) => {
            let mut c = Command::new(setsid);
            c.arg("-w").args(udisksctl);
            c
        }
        None => {
            let mut c = Command::new(&udisksctl[0]);
            c.args(&udisksctl[1..]);
            c
        }
    };
    command.arg(verb).arg("-b").arg(device);
    if passphrase.is_some() {
        command.args(["--key-file", "/dev/stdin"]);
    }
    if tools.setsid.is_none() {
        command.arg("--no-user-interaction");
    }
    let mut child = command
        .stdin(if passphrase.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    if let (Some(secret), Some(mut stdin)) = (passphrase, child.stdin.take()) {
        // one that fails before reading says why itself
        let _ = stdin.write_all(secret);
    }
    let out = child.wait_with_output()?;
    if out.status.success() { Ok(()) } else { Err(failure(&out.stderr)) }
}

fn failure(stderr: &[u8]) -> DriveError {
    let text = String::from_utf8_lossy(stderr);
    let text = text.trim();
    if text.contains("DeviceBusy") || text.contains("target is busy") {
        DriveError::Busy
    } else if text.contains("NotAuthorized") {
        DriveError::NotAllowed
    } else {
        DriveError::Failed(text.into())
    }
}

/// The names of the programs that hold something below one of `mounts` open or stand in it,
/// as `proc` (`/proc`) tells of those we may look into.
pub fn users(proc: &Path, mounts: &[PathBuf]) -> Vec<String> {
    let under = |link: PathBuf| {
        std::fs::read_link(link).is_ok_and(|at| mounts.iter().any(|m| at.starts_with(m)))
    };
    let mut names: Vec<String> = Vec::new();
    for process in std::fs::read_dir(proc).into_iter().flatten().flatten() {
        // `self` and `thread-self` are this program under other names
        let pid = process.file_name().to_str().and_then(|n| n.parse::<u32>().ok());
        if pid.is_none_or(|pid| pid == std::process::id()) {
            continue;
        }
        let at = process.path();
        let mut open = std::fs::read_dir(at.join("fd")).into_iter().flatten().flatten();
        if under(at.join("cwd")) || open.any(|fd| under(fd.path())) {
            let name = std::fs::read_to_string(at.join("comm")).unwrap_or_default();
            let name = name.trim().to_owned();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    names
}

/// Calls `changed` whenever the disks change, by this program's doing or another's: once for a
/// flurry of news, when `quiet` has passed without more. It watches until the program given
/// back is killed.
pub fn watch(tools: &Tools, quiet: Duration, changed: impl Fn() + Send + 'static) -> Option<Child> {
    let udisksctl = tools.udisksctl.as_ref()?;
    let mut child = Command::new(&udisksctl[0])
        .args(&udisksctl[1..])
        .arg("monitor")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let out = BufReader::new(child.stdout.take()?);
    let (said, news) = mpsc::channel();
    std::thread::spawn(move || {
        for _ in out.split(b'\n').map_while(Result::ok) {
            if said.send(()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while news.recv().is_ok() {
            while news.recv_timeout(quiet).is_ok() {}
            changed();
        }
    });
    Some(child)
}

/// One line of `lsblk -P`: `KEY="value"` pairs, awkward bytes as `\xHH`.
fn pairs(line: &[u8]) -> Vec<(&[u8], Vec<u8>)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(eq) = rest.iter().position(|&b| b == b'=') {
        let key = rest[..eq].trim_ascii();
        let Some(value) = rest[eq + 1..].strip_prefix(b"\"") else {
            break;
        };
        let Some(end) = value.iter().position(|&b| b == b'"') else {
            break;
        };
        out.push((key, unhex(&value[..end])));
        rest = &value[end + 1..];
    }
    out
}

fn unhex(value: &[u8]) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16);
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        if let [b'\\', b'x', h, l, ..] = value[i..]
            && let (Some(h), Some(l)) = (digit(h), digit(l))
        {
            out.push((h * 16 + l) as u8);
            i += 4;
        } else {
            out.push(value[i]);
            i += 1;
        }
    }
    out
}

fn size_name(size: u64) -> String {
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < 4 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.0} {} volume", ["B", "kB", "MB", "GB", "TB"][unit])
}

fn volumes(output: &[u8]) -> Vec<Volume> {
    #[derive(Default, Clone)]
    struct Row {
        device: Vec<u8>,
        parent: Vec<u8>,
        kind: Vec<u8>,
        fstype: String,
        label: String,
        model: String,
        size: u64,
        mounted: Vec<u8>,
        removable: bool,
        read_only: bool,
        parttype: String,
        usb: bool,
    }
    let rows: Vec<Row> = output
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|line| {
            let mut row = Row::default();
            for (key, value) in pairs(line) {
                let text = || String::from_utf8_lossy(&value).trim().to_string();
                let set = value == b"1";
                match key {
                    b"NAME" => row.device = value,
                    b"PKNAME" => row.parent = value,
                    b"TYPE" => row.kind = value,
                    b"FSTYPE" => row.fstype = text(),
                    b"LABEL" => row.label = text(),
                    b"MODEL" => row.model = text(),
                    b"SIZE" => row.size = text().parse().unwrap_or(0),
                    b"MOUNTPOINT" => row.mounted = value,
                    b"RM" | b"HOTPLUG" => row.removable |= set,
                    b"RO" => row.read_only = set,
                    b"PARTTYPE" => row.parttype = text().to_lowercase(),
                    b"TRAN" => row.usb = value == b"usb",
                    _ => {}
                }
            }
            row
        })
        .collect();
    let row = |device: &[u8]| rows.iter().find(|r| r.device == device);
    let mut out: Vec<Volume> = Vec::new();
    for r in &rows {
        // up through the partition and the lock to the disk
        let mut disk = r;
        let (mut removable, mut usb) = (r.removable, r.usb);
        let mut lock = None;
        for _ in 0..8 {
            let Some(up) = row(&disk.parent) else { break };
            disk = up;
            if up.fstype == "crypto_LUKS" {
                lock = Some(PathBuf::from(OsString::from_vec(up.device.clone())));
            }
            removable |= up.removable;
            usb |= up.usb;
        }
        let opened = r.fstype == "crypto_LUKS" && rows.iter().any(|c| c.parent == r.device);
        let system = matches!(&r.mounted[..], b"[SWAP]" | b"/boot" | b"/efi")
            || r.mounted.starts_with(b"/boot/")
            // the partition a machine starts from
            || r.parttype == "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" && !removable && !usb;
        let not_files = matches!(
            r.fstype.as_str(),
            "" | "swap" | "linux_raid_member" | "LVM2_member" | "zfs_member" | "squashfs"
        );
        if opened || system || not_files || r.kind == b"loop" {
            continue;
        }
        let path = |bytes: &[u8]| PathBuf::from(OsString::from_vec(bytes.to_vec()));
        let device = path(&r.device);
        if out.iter().any(|v| v.device == device) {
            continue;
        }
        let name = [&r.label, &disk.model]
            .into_iter()
            .find(|s| !s.is_empty())
            .map_or_else(|| size_name(r.size), |s| s.replace('_', " "));
        out.push(Volume {
            device,
            disk: path(&disk.device),
            name,
            locked: r.fstype == "crypto_LUKS",
            lock,
            fstype: r.fstype.clone(),
            size: r.size,
            mounted: (!r.mounted.is_empty()).then(|| path(&r.mounted)),
            kind: if r.kind == b"rom" {
                DriveKind::Optical
            } else if removable || usb {
                DriveKind::Removable
            } else {
                DriveKind::Internal
            },
            read_only: r.read_only,
        });
    }
    out
}

/// Whether `path` is on the volume mounted apart from the system's own.
pub fn is_on(volume: &Volume, path: &Path) -> bool {
    volume.mounted.as_deref().is_some_and(|m| m != Path::new("/") && path.starts_with(m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::test::Folder;

    const LIST: &str = concat!(
        "NAME=\"/dev/zram0\" TYPE=\"disk\" FSTYPE=\"swap\" MOUNTPOINT=\"[SWAP]\"\n",
        "NAME=\"/dev/nvme0n1\" TYPE=\"disk\" FSTYPE=\"\" MODEL=\"SK_hynix\" TRAN=\"nvme\"\n",
        "NAME=\"/dev/nvme0n1p1\" PKNAME=\"/dev/nvme0n1\" TYPE=\"part\" FSTYPE=\"vfat\" MOUNTPOINT=\"/boot\"\n",
        "NAME=\"/dev/nvme0n1p2\" PKNAME=\"/dev/nvme0n1\" TYPE=\"part\" FSTYPE=\"ext4\" SIZE=\"509960572928\" MOUNTPOINT=\"/\"\n",
        "NAME=\"/dev/sdb\" TYPE=\"disk\" MODEL=\"Stick\" RM=\"1\" TRAN=\"usb\"\n",
        "NAME=\"/dev/sdb1\" PKNAME=\"/dev/sdb\" TYPE=\"part\" FSTYPE=\"exfat\" LABEL=\"My\\x20\\x22x\\x22\" MOUNTPOINT=\"/run/media/u/My\\x20x\"\n",
        "NAME=\"/dev/sdb2\" PKNAME=\"/dev/sdb\" TYPE=\"part\" FSTYPE=\"crypto_LUKS\" SIZE=\"2000000000\"\n",
    );

    #[test]
    fn what_holds_files_is_listed() {
        let v = volumes(LIST.as_bytes());
        let names: Vec<_> = v.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["SK hynix", "My \"x\"", "Stick"]);
        assert_eq!(v[0].kind, DriveKind::Internal);
        assert_eq!(v[1].kind, DriveKind::Removable);
        assert_eq!(v[1].mounted.as_deref(), Some(Path::new("/run/media/u/My x")));
        assert_eq!(v[1].disk, Path::new("/dev/sdb"));
        assert!(v[2].locked);
        assert!(is_on(&v[1], Path::new("/run/media/u/My x/a")));
        assert!(!is_on(&v[0], Path::new("/home")));
    }

    #[test]
    fn an_opened_lock_shows_what_is_inside() {
        let text = format!(
            "{LIST}NAME=\"/dev/mapper/l\" PKNAME=\"/dev/sdb2\" TYPE=\"crypt\" FSTYPE=\"ext4\" LABEL=\"inside\"\n"
        );
        let v = volumes(text.as_bytes());
        assert_eq!(v.len(), 3);
        assert_eq!((v[2].name.as_str(), v[2].locked), ("inside", false));
        assert_eq!(v[2].disk, Path::new("/dev/sdb"));
        assert_eq!(v[2].kind, DriveKind::Removable);
        assert_eq!(v[2].lock.as_deref(), Some(Path::new("/dev/sdb2")));
    }

    /// Programs that are a shell script each, run by the shell so that none is
    /// started right after being written.
    fn tools(f: &Folder, udisks: &str) -> Tools {
        let lsblk = f.write("lsblk.sh", format!("cat <<'END'\n{LIST}END\n"));
        let log = f.0.join("log");
        let udisks =
            f.write("udisks.sh", format!("echo \"$@\" >> '{}'\n{udisks}\n", log.display()));
        let sh = |script: PathBuf| Some(vec!["/bin/sh".into(), script.into_os_string()]);
        let eject = f.write("eject.sh", format!("echo eject \"$@\" >> '{}'\n", log.display()));
        Tools { lsblk: sh(lsblk), udisksctl: sh(udisks), eject: sh(eject), setsid: None }
    }

    #[test]
    fn an_opened_lock_is_locked_before_the_power_goes() {
        let f = Folder::new();
        let tools = tools(&f, "");
        let inside = "NAME=\"/dev/mapper/l\" PKNAME=\"/dev/sdb2\" TYPE=\"crypt\" FSTYPE=\"ext4\" MOUNTPOINT=\"/m\"\n";
        f.write("lsblk.sh", format!("cat <<'END'\n{LIST}{inside}END\n"));
        eject(&tools, Path::new("/dev/sdb")).unwrap();
        let log = std::fs::read_to_string(f.0.join("log")).unwrap();
        let steps: Vec<_> = log.lines().map(|l| l.rsplit_once(" --").unwrap().0).collect();
        assert_eq!(
            steps,
            [
                "unmount -b /dev/sdb1",
                "unmount -b /dev/mapper/l",
                "lock -b /dev/sdb2",
                "power-off -b /dev/sdb"
            ]
        );
    }

    #[test]
    fn a_disc_is_thrown_out() {
        let f = Folder::new();
        eject(&tools(&f, ""), Path::new("/dev/sr0")).unwrap();
        assert_eq!(std::fs::read_to_string(f.0.join("log")).unwrap(), "eject /dev/sr0\n");
    }

    #[test]
    fn ejecting_unmounts_what_is_on_the_disk_first() {
        let f = Folder::new();
        eject(&tools(&f, ""), Path::new("/dev/sdb")).unwrap();
        assert_eq!(
            std::fs::read_to_string(f.0.join("log")).unwrap(),
            "unmount -b /dev/sdb1 --no-user-interaction\n\
             power-off -b /dev/sdb --no-user-interaction\n"
        );
    }

    #[test]
    fn a_disk_in_use_is_not_powered_off() {
        let f = Folder::new();
        let tools = tools(&f, "echo 'udisks: target is busy' >&2; exit 1");
        let e = eject(&tools, Path::new("/dev/sdb")).unwrap_err();
        assert!(matches!(e, DriveError::Busy));
        let log = std::fs::read_to_string(f.0.join("log")).unwrap();
        assert!(!log.contains("power-off"));
    }

    #[test]
    fn a_flurry_of_news_is_told_once() {
        let f = Folder::new();
        let tools = tools(&f, "echo a; echo b; echo c; exec sleep 5");
        let (told, news) = mpsc::channel();
        let mut child = watch(&tools, Duration::from_millis(100), move || {
            let _ = told.send(());
        })
        .unwrap();
        news.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(news.recv_timeout(Duration::from_millis(300)).is_err());
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
