//! The picture on the clipboard, and written to whoever pastes.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use crate::backend::board::{Board, Heard, Paste};
use crate::backend::cpu_time::monotonic;
use crate::backend::poll::PollSet;

const KIND: &str = "image/png";
/// How long pastes may go on once something else is copied.
const LAST_PASTES: Duration = Duration::from_secs(10);
/// How many pastes at once; of more, the oldest is given up.
const PASTES: usize = 64;

pub struct Clipboard {
    board: Board,
    source: u32,
}

impl Clipboard {
    /// Offers a picture to be shown by `serve`, instead of what was copied
    /// before.
    pub fn offer(socket: UnixStream) -> io::Result<Self> {
        let mut board = Board::open(socket)?;
        let source = board.copy([KIND])?;
        board.round_trip()?;
        Ok(Clipboard { board, source })
    }

    /// Writes `picture` to whoever pastes, until something else is copied or
    /// xic is gone.
    pub fn serve(mut self, picture: Vec<u8>) -> io::Result<()> {
        let picture = Arc::new(picture);
        let mut pastes: Vec<Paste> = Vec::new();
        let mut set = PollSet::default();
        let mut until = None;
        loop {
            while let Some(heard) = self.board.heard() {
                match heard {
                    Heard::Paste { into, .. } => {
                        if pastes.len() == PASTES {
                            pastes.remove(0);
                        }
                        pastes.push(Paste::new(into, Arc::clone(&picture))?);
                    }
                    Heard::Replaced(source) if source == self.source => {
                        until = Some(monotonic() + LAST_PASTES);
                    }
                    Heard::Copied(Some(offer)) => self.board.let_go(&offer)?,
                    Heard::Replaced(_) | Heard::Copied(None) | Heard::Rules(_) | Heard::Left => {}
                }
            }
            pastes.retain_mut(Paste::go_on);
            let left = until.map(|until| until.saturating_sub(monotonic()));
            if left.is_some_and(|left| pastes.is_empty() || left.is_zero()) {
                return Ok(());
            }
            set.clear();
            self.board.watch(&mut set);
            for paste in &pastes {
                set.watch_unread(paste.as_fd(), true);
            }
            set.wait(left)?;
            if set.readable(0) && !self.board.read()? {
                return Ok(());
            }
        }
    }
}
