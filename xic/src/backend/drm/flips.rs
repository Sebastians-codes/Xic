//! Which of the two scanout images is on screen, drawn or awaited, and when
//! the next picture may be made. Pure.

use std::time::Duration;

/// The images kept: one on screen while the other is drawn.
pub const IMAGES: usize = 2;

/// How many commits in a row the kernel may refuse before there is no use in
/// trying on.
pub const REFUSALS: u8 = 3;

/// How long after the first refused commit the next one is made, and after
/// each one more: what refused it may pass, as a display still being set up
/// at boot.
const WAITS: [Duration; 2] = [Duration::from_millis(100), Duration::from_secs(1)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Commit {
    pub image: usize,
    /// The picture's number, which its flip is told by.
    pub picture: u32,
    /// Someone waits to hear of the next refresh.
    pub again: bool,
}

#[derive(Debug, Default)]
pub struct Flips {
    front: Option<usize>,
    /// Drawn, and waiting for the GPU before it is committed.
    drawing: Option<Commit>,
    /// Committed, and waiting for its flip.
    pending: Option<Commit>,
    pictures: u32,
    paused: bool,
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
        !self.paused && !held && self.drawing.is_none() && self.pending.is_none()
    }

    /// The image on screen.
    pub fn front(&self) -> Option<usize> {
        self.front
    }

    /// The image to draw the next picture into.
    pub fn back(&self) -> usize {
        self.front.map_or(0, |front| (front + 1) % IMAGES)
    }

    pub fn modeset_due(&self) -> bool {
        self.unset
    }

    /// A new picture of this image.
    pub fn picture(&mut self, image: usize, again: bool) -> Commit {
        self.pictures = self.pictures.wrapping_add(1);
        Commit {
            image,
            picture: self.pictures,
            again,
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
        self.front = None;
    }

    /// So many commits were refused that the display takes none.
    pub fn hopeless(&self) -> bool {
        self.refusals >= REFUSALS
    }

    /// A flip is done; the commit it was of, unless it is one forgotten.
    pub fn flipped(&mut self, picture: u32) -> Option<Commit> {
        let done = self.pending.take_if(|c| c.picture == picture)?;
        self.front = Some(done.image);
        Some(done)
    }

    /// The display is no longer ours: what was under way will not be shown.
    /// Returns the picture lost.
    pub fn pause(&mut self) -> Option<u32> {
        self.paused = true;
        let drawn = self.drawing.take();
        let lost = self.pending.take().or(drawn);
        self.front = None;
        lost.map(|c| c.picture)
    }

    /// It is ours again, in whatever state another left it.
    pub fn resume(&mut self) {
        self.paused = false;
        self.unset = true;
        self.refusals = 0;
        self.wait = Wait::Nothing;
    }

    pub fn paused(&self) -> bool {
        self.paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(flips: &mut Flips) -> Commit {
        let commit = flips.picture(flips.back(), true);
        flips.committed(commit);
        assert_eq!(flips.flipped(commit.picture), Some(commit));
        commit
    }

    #[test]
    fn accepts_a_picture_only_once_the_last_one_is_on_screen() {
        let mut flips = Flips::new();
        assert!(flips.ready() && flips.modeset_due());
        let commit = flips.picture(flips.back(), false);
        flips.committed(commit);
        assert!(!flips.ready() && !flips.modeset_due());
        assert_eq!(flips.flipped(commit.picture), Some(commit));
        assert!(flips.ready());
        assert_eq!((flips.front(), flips.back()), (Some(0), 1));
        shown(&mut flips);
        assert_eq!((flips.front(), flips.back()), (Some(1), 0));
    }

    #[test]
    fn a_picture_the_gpu_draws_holds_the_next_one_back() {
        let mut flips = Flips::new();
        let commit = flips.picture(0, false);
        flips.draw(commit);
        assert!(!flips.ready() && flips.awaits_gpu());
        assert_eq!(flips.drawn(), Some(commit));
        assert_eq!(flips.drawn(), None);
    }

    #[test]
    fn rejects_the_flip_of_another_picture() {
        let mut flips = Flips::new();
        let commit = flips.picture(0, false);
        flips.committed(commit);
        assert_eq!(flips.flipped(commit.picture + 1), None);
        assert!(!flips.ready());
    }

    const MS: Duration = Duration::from_millis(1);

    /// A commit refused at `now`, and the wait it asks for sat out; when
    /// that was over.
    fn refused_at(flips: &mut Flips, now: Duration) -> Duration {
        flips.refused();
        let at = flips.held_until(now).unwrap_or(now);
        flips.release(at);
        at
    }

    #[test]
    fn accepts_another_try_with_a_mode_set_some_time_after_a_refused_commit() {
        let mut flips = Flips::new();
        shown(&mut flips);
        flips.refused();
        flips.darkened();
        assert_eq!(flips.front(), None);
        assert!(!flips.ready() && flips.modeset_due());
        assert_eq!(flips.held_until(7 * MS), Some(107 * MS));
        // The time named first stays, and only its coming lets go.
        assert_eq!(flips.held_until(50 * MS), Some(107 * MS));
        flips.release(106 * MS);
        assert!(!flips.ready());
        flips.release(107 * MS);
        assert!(flips.ready());
        assert_eq!(flips.held_until(108 * MS), None);
        // The mode set and a flip go through: all is forgotten.
        shown(&mut flips);
        shown(&mut flips);
        flips.refused();
        assert_eq!(flips.held_until(200 * MS), Some(300 * MS));
    }

    #[test]
    fn rejects_further_pictures_once_commit_after_commit_is_refused() {
        let mut flips = Flips::new();
        let mut now = Duration::ZERO;
        // Mode sets going through between refused flips do not count.
        for _ in 0..REFUSALS {
            assert!(!flips.hopeless() && flips.ready());
            shown(&mut flips);
            now = refused_at(&mut flips, now);
        }
        assert!(flips.hopeless() && !flips.ready());
        assert_eq!(flips.held_until(now), None, "nothing to wait for");
        // Longer the second time: over a second in all.
        assert_eq!(now, 1100 * MS);
        // Taken from us and given back, it is tried anew.
        flips.pause();
        flips.resume();
        assert!(flips.ready());
    }

    #[test]
    fn a_pause_ends_the_wait_for_a_refused_commit() {
        let mut flips = Flips::new();
        flips.refused();
        flips.pause();
        flips.resume();
        assert!(flips.ready());
    }

    #[test]
    fn a_pause_loses_what_was_under_way_and_ends_in_a_modeset() {
        let mut flips = Flips::new();
        shown(&mut flips);
        let commit = flips.picture(flips.back(), false);
        flips.committed(commit);
        assert_eq!(flips.pause(), Some(commit.picture));
        assert!(!flips.ready() && flips.paused());
        // Its flip may still arrive.
        assert_eq!(flips.flipped(commit.picture), None);
        flips.resume();
        assert!(flips.ready() && flips.modeset_due());
        assert_eq!(flips.front(), None);
        assert_eq!(flips.pause(), None);
    }
}
