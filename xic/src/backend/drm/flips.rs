//! Which of the two scanout images is on screen, drawn or awaited, and when
//! the next picture may be made. Pure.

/// The images kept: one on screen while the other is drawn.
pub const IMAGES: usize = 2;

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
        !self.paused && self.drawing.is_none() && self.pending.is_none()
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
        self.pending = Some(commit);
        self.unset = false;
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
