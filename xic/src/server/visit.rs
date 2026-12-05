//! The input serials a client was sent since the keyboard came to it: what
//! it may name to take a selection for as long as the keyboard stays.

/// Input serials have numbers of their own, with this bit, so that the ones
/// of one client run without gaps for as long as only it gets input.
const INPUT: u32 = 0x8000_0000;

/// Runs of serials kept. A run ends only when another client is sent input
/// meanwhile; beyond this many the oldest is forgotten.
const RUNS: usize = 64;

/// The next input serial after `count` of them.
pub fn input_serial(count: u32) -> u32 {
    INPUT | count
}

/// Held in place for every client: focus changes with the pointer, which
/// must not allocate.
#[derive(Debug)]
pub struct Visit {
    /// The keyboard is there.
    on: bool,
    /// First and last serial of each run, oldest first.
    runs: [(u32, u32); RUNS],
    used: usize,
}

impl Default for Visit {
    fn default() -> Self {
        Visit {
            on: false,
            runs: [(0, 0); RUNS],
            used: 0,
        }
    }
}

impl Visit {
    /// The keyboard came, or was already there.
    pub fn begin(&mut self) {
        self.on = true;
    }

    /// The keyboard left: nothing it was sent holds any more.
    pub fn end(&mut self) {
        (self.on, self.used) = (false, 0);
    }

    /// A serial sent to the client, which counts while the keyboard is there.
    pub fn note(&mut self, serial: u32) {
        if !self.on {
            return;
        }
        let last = self.used.checked_sub(1).map(|at| &mut self.runs[at]);
        if let Some(run) = last.filter(|run| run.1.checked_add(1) == Some(serial)) {
            run.1 = serial;
            return;
        }
        if self.used == RUNS {
            self.runs.copy_within(1.., 0);
            self.used -= 1;
        }
        self.runs[self.used] = (serial, serial);
        self.used += 1;
    }

    pub fn holds(&self, serial: u32) -> bool {
        let runs = &self.runs[..self.used];
        runs.iter().any(|&(from, to)| (from..=to).contains(&serial))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_every_serial_noted_however_many_run_on() {
        let mut visit = Visit::default();
        visit.begin();
        for count in 1..100_000 {
            visit.note(input_serial(count));
        }
        assert!(visit.holds(input_serial(1)));
        assert!(visit.holds(input_serial(99_999)));
    }

    #[test]
    fn rejects_what_went_to_others_and_only_forgets_past_many_runs() {
        let mut visit = Visit::default();
        visit.begin();
        // Every other serial goes to someone else.
        for count in 0..RUNS as u32 {
            visit.note(input_serial(2 * count));
        }
        assert!(visit.holds(input_serial(0)));
        assert!(!visit.holds(input_serial(1)));
        assert!(!visit.holds(2), "no input serial at all");
        visit.note(input_serial(1000));
        assert!(!visit.holds(input_serial(0)), "pushed out");
        assert!(visit.holds(input_serial(2)));
    }

    #[test]
    fn accepts_nothing_once_the_keyboard_left_and_nothing_from_before_it_came() {
        let mut visit = Visit::default();
        visit.note(input_serial(1));
        visit.begin();
        visit.note(input_serial(2));
        assert!(!visit.holds(input_serial(1)));
        assert!(visit.holds(input_serial(2)));
        visit.end();
        visit.note(input_serial(3));
        assert!(!visit.holds(input_serial(2)) && !visit.holds(input_serial(3)));
    }
}
