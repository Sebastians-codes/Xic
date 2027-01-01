//! Which of the two scanout images is on screen, drawn or awaited, and when
//! the next picture may be made. Pure.

use std::time::Duration;

use crate::server::Lent;

/// The images kept: one on screen while the other is drawn.
pub const IMAGES: usize = 2;

/// How many commits in a row the kernel may refuse before there is no use in
/// trying on.
pub const REFUSALS: u8 = 3;

/// How long after the first refused commit the next one is made, and after
/// each one more: what refused it may pass, as a display still being set up
/// at boot.
const WAITS: [Duration; 2] = [Duration::from_millis(100), Duration::from_secs(1)];

/// What a picture is shown from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// One of the images we draw into.
    Image(usize),
    /// A client's own buffer, scanned out as it is: the one of this serial,
    /// on loan until the display shows something else.
    Client { serial: u64, lent: Lent },
    /// What is on screen stays: only another plane is told something.
    Kept,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Commit {
    pub source: Source,
    /// The picture's number, which its flip is told by.
    pub picture: u32,
    /// Someone waits to hear of the next refresh.
    pub again: bool,
    /// Its client asks for it at once, tearing; once committed, whether it
    /// went that way.
    pub tear: bool,
}

#[derive(Debug, Default)]
pub struct Flips {
    front: Option<Source>,
    /// Loans over, until taken.
    returned: Vec<Lent>,
    /// Drawn, and waiting for the GPU before it is committed.
    drawing: Option<Commit>,
    /// Committed, and waiting for its flip.
    pending: Option<Commit>,
    pictures: u32,
    paused: bool,
    /// The display is to be off, and whether it is.
    asleep: bool,
    dark: bool,
    /// The display's mode has to be set with the next commit.
    unset: bool,
    /// Commits refused since a flip last went through.
    refusals: u8,
    wait: Wait,
}

/// What a refused commit holds the next picture back for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Wait {
    #[default]
    Nothing,
    /// A time yet to be named.
    Time,
    Until(Duration),
}

impl Flips {
    pub fn new() -> Self {
        Flips::starting(0)
    }

    /// With pictures numbered from after `base`.
    pub fn starting(base: u32) -> Self {
        Flips {
            unset: true,
            pictures: base,
            ..Flips::default()
        }
    }

    /// Whether another picture can be made now.
    pub fn ready(&self) -> bool {
        let held = self.hopeless() || self.wait != Wait::Nothing;
        !self.paused && !self.asleep && !held && self.drawing.is_none() && self.pending.is_none()
    }

    /// A commit is on its way to the screen.
    pub fn in_flight(&self) -> bool {
        self.pending.is_some()
    }

    /// What is on screen.
    pub fn front(&self) -> Option<Source> {
        self.front
    }

    /// The image to draw the next picture into: one not on screen.
    pub fn back(&self) -> usize {
        match self.front {
            Some(Source::Image(front)) => (front + 1) % IMAGES,
            Some(Source::Client { .. } | Source::Kept) | None => 0,
        }
    }

    /// The loan of a commit that is not, or no longer, on its way to the
    /// screen is over.
    pub fn done_with(&mut self, source: Option<Source>) {
        if let Some(Source::Client { lent, .. }) = source {
            self.returned.push(lent);
        }
    }

    /// Moves the loans that are over into `into`.
    pub fn take_returned(&mut self, into: &mut Vec<Lent>) {
        into.append(&mut self.returned);
    }

    pub fn modeset_due(&self) -> bool {
        self.unset
    }

    /// A new picture shown from `source`.
    pub fn picture(&mut self, source: Source, again: bool) -> Commit {
        self.pictures = self.pictures.wrapping_add(1);
        Commit {
            source,
            picture: self.pictures,
            again,
            tear: false,
        }
    }

    /// It waits for the GPU.
    pub fn draw(&mut self, commit: Commit) {
        self.drawing = Some(commit);
    }

    /// The GPU is done: what to commit.
    pub fn drawn(&mut self) -> Option<Commit> {
        self.drawing.take()
    }

    pub fn awaits_gpu(&self) -> bool {
        self.drawing.is_some()
    }

    /// It went to the kernel.
    pub fn committed(&mut self, commit: Commit) {
        // A mode set going through says nothing of the flips after it.
        if !self.unset {
            self.refusals = 0;
        }
        self.pending = Some(commit);
        self.unset = false;
        self.wait = Wait::Nothing;
    }

    /// The kernel refused a commit: the next one sets the mode anew, once
    /// some time has passed.
    pub fn refused(&mut self) {
        self.unset = true;
        self.refusals = self.refusals.saturating_add(1);
        self.wait = match self.hopeless() {
            true => Wait::Nothing,
            false => Wait::Time,
        };
    }

    /// When the next picture may be made after a refused commit, counted
    /// from `now` the first time this is asked; `None` if nothing holds it.
    pub fn held_until(&mut self, now: Duration) -> Option<Duration> {
        if self.wait == Wait::Time {
            let at = usize::from(self.refusals.saturating_sub(1));
            let wait = WAITS[at.min(WAITS.len() - 1)];
            self.wait = Wait::Until(now.saturating_add(wait));
        }
        match self.wait {
            Wait::Until(at) => Some(at),
            Wait::Nothing | Wait::Time => None,
        }
    }

    /// Lets the next picture be made if its time has come by `now`.
    pub fn release(&mut self, now: Duration) {
        if matches!(self.wait, Wait::Until(at) if at <= now) {
            self.wait = Wait::Nothing;
        }
    }

    /// Nothing is on the screen any more: the next picture is a whole one.
    pub fn darkened(&mut self) {
        let front = self.front.take();
        self.done_with(front);
    }

    /// So many commits were refused that the display takes none.
    pub fn hopeless(&self) -> bool {
        self.refusals >= REFUSALS
    }

    /// A flip is done; the commit it was of, unless it is one forgotten.
    pub fn flipped(&mut self, picture: u32) -> Option<Commit> {
        let done = self.pending.take_if(|c| c.picture == picture)?;
        if done.source != Source::Kept {
            let before = self.front.replace(done.source);
            self.done_with(before);
        }
        Some(done)
    }

    /// The display is no longer ours: what was under way will not be shown.
    /// Returns the picture lost.
    pub fn pause(&mut self) -> Option<u32> {
        // Whoever has it next may light it.
        (self.paused, self.dark) = (true, false);
        let drawn = self.drawing.take();
        let lost = self.pending.take().or(drawn);
        self.done_with(lost.map(|c| c.source));
        self.darkened();
        // One that showed nothing new is lost to nobody.
        let lost = lost.filter(|c| c.source != Source::Kept);
        lost.map(|c| c.picture)
    }

    /// It is ours again, in whatever state another left it.
    pub fn resume(&mut self) {
        self.paused = false;
        self.unset = true;
        self.refusals = 0;
        self.wait = Wait::Nothing;
    }

    /// No picture from now on: the display is to be off.
    pub fn sleep(&mut self) {
        self.asleep = true;
    }

    /// It is off, and nothing is on it.
    pub fn gone_dark(&mut self) {
        (self.dark, self.unset) = (true, true);
        self.darkened();
    }

    /// Whether the display is to be off.
    pub fn asleep(&self) -> bool {
        self.asleep
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    /// It is to show pictures again; whether it was off, so that the next
    /// one is a whole one that sets the mode.
    pub fn wake(&mut self) -> bool {
        self.asleep = false;
        std::mem::take(&mut self.dark)
    }

    pub fn paused(&self) -> bool {
        self.paused
    }
}

#[cfg(test)]
mod tests;
