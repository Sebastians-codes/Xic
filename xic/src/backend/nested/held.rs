//! A picture the GPU has not finished is committed to the host only once it
//! has: a host handed a buffer with its fence still pending may show it a
//! refresh later than one that is ready. Nothing waits; the loop watches the
//! fence.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use layout::Rect;

use super::Nested;
use crate::backend::poll;

/// A commit waiting for its picture.
struct Commit {
    buffer: u32,
    again: bool,
    picture: Option<u32>,
    fence: OwnedFd,
}

#[derive(Default)]
pub(super) struct Held {
    commit: Option<Commit>,
    /// The damage of that commit; kept for its capacity.
    changed: Vec<Rect>,
}

impl Nested {
    /// Commits `buffer`, a picture that is drawn once `fence` signals; `None`
    /// if it is drawn already.
    pub(super) fn commit_when(
        &mut self,
        buffer: u32,
        changed: &[Rect],
        again: bool,
        fence: Option<BorrowedFd<'_>>,
    ) -> io::Result<()> {
        // The picture holds what clients show now, whenever it is committed.
        let picture = self.picture();
        let Some(fence) = fence.filter(|&f| !poll::ready(f).unwrap_or(true)) else {
            return self.attach(buffer, changed, again, picture);
        };
        self.held.changed.clear();
        self.held.changed.extend_from_slice(changed);
        self.held.commit = Some(Commit {
            buffer,
            again,
            picture,
            fence: fence.try_clone_to_owned()?,
        });
        Ok(())
    }

    /// Commits the held picture if it is drawn by now.
    pub(super) fn commit_held(&mut self) -> io::Result<()> {
        let drawn = self.held.commit.as_ref();
        if !drawn.is_some_and(|c| poll::ready(c.fence.as_fd()).unwrap_or(true)) {
            return Ok(());
        }
        let Some(commit) = self.held.commit.take() else {
            return Ok(());
        };
        let changed = std::mem::take(&mut self.held.changed);
        let sent = self.attach(commit.buffer, &changed, commit.again, commit.picture);
        self.held.changed = changed;
        sent
    }

    /// The fence a commit waits for.
    pub(super) fn held_fence(&self) -> Option<BorrowedFd<'_>> {
        self.held.commit.as_ref().map(|c| c.fence.as_fd())
    }

    pub(super) fn holding(&self) -> bool {
        self.held.commit.is_some()
    }

    /// The picture will never be committed.
    pub(super) fn drop_held(&mut self) {
        self.held.commit = None;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    use super::*;
    use crate::backend::clock::Clock;

    /// What the host has been sent and not yet read, in bytes.
    fn sent(nested: &mut Nested, host: &mut UnixStream) -> usize {
        nested.flush().unwrap();
        let mut bytes = Vec::new();
        // Ends with `WouldBlock` once all is read.
        let _ = host.read_to_end(&mut bytes);
        bytes.len()
    }

    fn started() -> (Nested, UnixStream) {
        let (ours, mut host) = UnixStream::pair().unwrap();
        host.set_nonblocking(true).unwrap();
        let mut nested = Nested::new(ours, Clock::manual()).unwrap();
        sent(&mut nested, &mut host);
        (nested, host)
    }

    #[test]
    fn a_picture_still_being_drawn_is_committed_once_its_fence_signals() {
        let (mut nested, mut host) = started();
        let (fence, mut gpu) = std::io::pipe().unwrap();
        let damage = [Rect::new(0, 0, 4, 4)];
        nested
            .commit_when(7, &damage, false, Some(fence.as_fd()))
            .unwrap();
        assert!(nested.holding() && nested.gpu_wait(false).is_some());
        nested.gpu_signalled();
        assert_eq!(sent(&mut nested, &mut host), 0, "not drawn yet");
        gpu.write_all(&[1]).unwrap();
        nested.gpu_signalled();
        assert!(sent(&mut nested, &mut host) > 0);
        assert!(!nested.holding() && nested.gpu_wait(false).is_none());
    }

    #[test]
    fn a_picture_already_drawn_is_committed_at_once() {
        let (mut nested, mut host) = started();
        let (fence, mut gpu) = std::io::pipe().unwrap();
        gpu.write_all(&[1]).unwrap();
        nested
            .commit_when(7, &[], false, Some(fence.as_fd()))
            .unwrap();
        assert!(!nested.holding());
        assert!(sent(&mut nested, &mut host) > 0);
    }
}
