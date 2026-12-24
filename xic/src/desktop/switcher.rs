//! Alt+Tab's state: the windows in the order they were used and, while one
//! is choosing, the row chosen among. Choosing changes no order. Pure.

pub mod cards;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    /// At this place of the row.
    Choosing(usize),
    /// Esc, or a bind of something else: go nowhere.
    Staying,
}

#[derive(Debug)]
pub struct Switcher<W> {
    /// The most recently used first; every window there is.
    recent: Vec<W>,
    /// Those being chosen among, as they were when choosing began.
    row: Vec<W>,
    state: State,
}

impl<W> Default for Switcher<W> {
    fn default() -> Self {
        Switcher {
            recent: Vec::new(),
            row: Vec::new(),
            state: State::Idle,
        }
    }
}

impl<W: Copy + PartialEq> Switcher<W> {
    /// A new window: the last to be gone to until it is used.
    pub fn opened(&mut self, window: W) {
        if !self.recent.contains(&window) {
            self.recent.push(window);
        }
    }

    /// The focus is on this window: it is the latest used, unless one is
    /// choosing.
    pub fn used(&mut self, window: W) {
        let at = self.recent.iter().position(|&w| w == window);
        if let Some(at) = at.filter(|_| !self.active()) {
            self.recent[..=at].rotate_right(1);
        }
    }

    pub fn closed(&mut self, window: W) {
        self.recent.retain(|&w| w != window);
        let Some(gone) = self.row.iter().position(|&w| w == window) else {
            return;
        };
        self.row.remove(gone);
        if let State::Choosing(at) = self.state {
            self.state = match self.row.len() {
                0 => State::Staying,
                len => State::Choosing((at - usize::from(gone < at)) % len),
            };
        }
    }

    /// From the first key until Alt is let go.
    pub fn active(&self) -> bool {
        self.state != State::Idle
    }

    /// Every window there is, the one used last first.
    pub fn recent(&self) -> &[W] {
        &self.recent
    }

    /// The window used last of all there are.
    pub fn latest(&self) -> Option<W> {
        self.recent.first().copied()
    }

    /// One step along the row, round its ends. The first one lays the row out
    /// of the windows `among` accepts and steps off `current`, or goes to the
    /// latest used when the focus is on none.
    pub fn step(&mut self, current: Option<W>, back: bool, among: impl Fn(W) -> bool) {
        let len = match self.state {
            State::Choosing(_) => self.row.len(),
            State::Idle | State::Staying => {
                self.row.clear();
                let row = self.recent.iter().copied().filter(|&w| among(w));
                self.row.extend(row);
                self.row.len()
            }
        };
        if len == 0 {
            return;
        }
        let from = match self.state {
            State::Choosing(at) => Some(at),
            _ => (self.row.first().copied() == current).then_some(0),
        };
        let at = match (from, back) {
            (Some(at), false) => (at + 1) % len,
            (Some(at), true) => (at + len - 1) % len,
            (None, false) => 0,
            (None, true) => len - 1,
        };
        self.state = State::Choosing(at);
    }

    /// Go nowhere; the row is laid out anew by the next step.
    pub fn stay(&mut self) {
        if self.active() {
            self.state = State::Staying;
        }
    }

    /// Those being chosen among.
    pub fn row(&self) -> &[W] {
        &self.row
    }

    /// Chooses this one of the row; whether it is there to be chosen.
    pub fn pick(&mut self, window: W) -> bool {
        let at = self.row.iter().position(|&w| w == window);
        let at = at.filter(|_| self.chosen().is_some());
        if let Some(at) = at {
            self.state = State::Choosing(at);
        }
        at.is_some()
    }

    pub fn chosen(&self) -> Option<W> {
        match self.state {
            State::Choosing(at) => self.row.get(at).copied(),
            State::Idle | State::Staying => None,
        }
    }

    /// Alt was let go: the window to go to, if any.
    pub fn end(&mut self) -> Option<W> {
        let chosen = self.chosen();
        self.state = State::Idle;
        self.row.clear();
        chosen
    }
}

#[cfg(test)]
mod tests;
