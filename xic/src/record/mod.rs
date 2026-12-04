//! Record and replay (`XIC_RECORD`, `xic replay`): every input of the loop
//! written down, and run again headless. `format` is the file, `replay` runs
//! it; here is the writer. It knows nothing of what inputs mean.

mod format;
mod replay;
mod watch;

use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use wire::conn::Conn;

pub use format::{Error, Header, Record, VERSION, parse};
pub use replay::{Replayed, replay};

use crate::desktop;
use watch::Watched;

/// Opens an empty file only its owner can read: a recording holds every key
/// pressed and every byte clients sent. A device is written to as it is.
fn private(path: &Path) -> io::Result<File> {
    let mut how = File::options();
    let file = how
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    // The mode above is for a new file only.
    if file.metadata()?.is_file() {
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

#[derive(Debug)]
pub struct Recorder {
    file: File,
    /// Reused for every record.
    buffer: Vec<u8>,
    /// The descriptors clients sent, to see their files grow.
    watched: Watched,
}

impl Recorder {
    pub fn create(path: &Path, options: desktop::Options) -> io::Result<Self> {
        let mut recorder = Recorder {
            file: private(path)?,
            buffer: Vec::new(),
            watched: Watched::default(),
        };
        format::header(&mut recorder.buffer, &Header { options });
        recorder.file.write_all(&recorder.buffer)?;
        Ok(recorder)
    }

    /// Writes one record at once, so that a crash loses nothing before it.
    pub fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
        if let Record::Gone { number } = record {
            self.watched.forget(*number);
        }
        self.buffer.clear();
        format::record(&mut self.buffer, record);
        self.file.write_all(&self.buffer)
    }

    /// Records what the last read of a client's socket brought. Descriptors
    /// are described by their size; their contents are not kept. A client
    /// grows a file before it says so, so growth is looked for first.
    pub fn received(&mut self, number: u64, conn: &Conn) -> io::Result<()> {
        for grown in self.watched.grown(number)? {
            self.write(&grown)?;
        }
        let mut fds = Vec::new();
        for fd in conn.last_read_fds() {
            fds.push(self.watched.add(number, fd)?);
        }
        self.write(&Record::Read {
            number,
            bytes: conn.last_read(),
            fds,
        })
    }
}
