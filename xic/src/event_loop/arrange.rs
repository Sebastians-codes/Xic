//! The turn between the server and the desktop after every input.

use std::time::Duration;

use layout::Point;

use super::{EventLoop, Input};
use crate::backend::Event;
use crate::log::Level;

/// What the last arranging left. While only time passes and the pointer
/// moves, as a mouse has it a thousand times a second and more, windows and
/// surfaces are where they were, and are not looked at again.
#[derive(Debug, Default)]
pub(super) struct Rest {
    /// How often in a row all was arranged with nothing new: the first may
    /// have changed what the next one sees.
    rounds: u8,
    /// [`crate::desktop::Desktop::applied`] then.
    applied: u64,
    pointer: Option<Point>,
    /// Whether a descriptor the loop waits for may have been closed since it
    /// last waited, and when all were last asked about.
    closed: bool,
    asked: Duration,
    /// How often the arranging under way went round, and whether the last
    /// one stopped with more to do.
    turns: u32,
    unfinished: bool,
    /// Whether the one before it did.
    before: bool,
}

/// How often one arranging goes round at most: a few times is common. The
/// rest is the next turn's, so that nothing a client finds to ask keeps the
/// loop from the keyboard and the other clients.
const ROUNDS: u32 = 100;

impl Rest {
    /// An arranging begins.
    fn begin(&mut self) {
        self.before = std::mem::take(&mut self.unfinished);
        self.turns = 0;
    }

    /// Whether the arranging under way, with more to do, goes round again.
    fn goes_round(&mut self) -> bool {
        self.turns += 1;
        self.unfinished = self.turns >= ROUNDS;
        if self.unfinished {
            self.disturb();
            if !self.before {
                crate::log!(Level::Warn, "windows and clients went round {ROUNDS} times");
            }
        }
        !self.unfinished
    }

    /// Whether the last arranging left more to do, which no socket tells of.
    pub fn unfinished(&self) -> bool {
        self.unfinished
    }

    /// Something other than time and the pointer may have changed.
    pub fn disturb(&mut self) {
        self.rounds = 0;
    }

    /// A descriptor the loop waits for may have been closed.
    pub fn closed(&mut self) {
        self.closed = true;
    }

    /// Whether the loop's descriptors, fences aside, are the files they were
    /// when this was last asked. Now and then it is not taken for granted.
    pub fn same_files(&mut self, now: Duration) -> bool {
        const TRUSTED: Duration = Duration::from_secs(1);
        let same = !std::mem::take(&mut self.closed) && now < self.asked + TRUSTED;
        if !same {
            self.asked = now;
        }
        same
    }

    /// What may be elsewhere than it was, now that the layout was given
    /// `applied` actions and the desktop or the server has `news`.
    fn look(&mut self, applied: u64, news: bool) -> Look {
        if news || self.applied != applied {
            self.disturb();
            self.applied = applied;
            return Look::All;
        }
        match self.rounds {
            0 | 1 => Look::Asked,
            _ => Look::Nothing,
        }
    }
}

/// What one arranging looks at again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    /// Where the layout has the windows, and all that goes by it.
    All,
    /// The windows are where they were: only what clients that sent requests
    /// made of their surfaces, and what the pointer is over.
    Asked,
    /// Only time passed, or the pointer moved.
    Nothing,
}

/// Whether `input` is no more than time passing or the pointer moving: what
/// follows from it goes through the desktop, which says so.
pub(super) fn moves_only(input: &Input) -> bool {
    match input {
        Input::Clock(_) => true,
        Input::Backend(event) | Input::Monitor(_, event) => {
            matches!(
                event,
                Event::Pointer { .. } | Event::Relative(_) | Event::At(_)
            )
        }
        _ => false,
    }
}

impl EventLoop {
    /// Says whether what draws the monitor can blur, as a backend does.
    pub fn renderer_blurs(&mut self, can: bool) {
        self.input(Input::RendererBlurs(can));
    }

    /// What draws the monitors can blur, or cannot: the clients and the
    /// desktop's own panels go by it.
    pub(super) fn heed_renderer(&mut self, can: bool) {
        self.desktop.renderer_blurs(can);
        self.server.renderer_blurs(can);
    }

    /// Passes what clients' windows asked on to the desktop, and its answers
    /// back, until neither has more to say.
    pub(super) fn arrange(&mut self) {
        self.rest.disturb();
        self.arrange_again();
    }

    /// The same where every change since the last time was an input, or
    /// disturbed `rest`.
    pub(super) fn arrange_again(&mut self) {
        self.follow_questions();
        self.follow_captured();
        self.rest.begin();
        while self.arrange_once() && self.rest.goes_round() {}
        self.rest.rounds = self.rest.rounds.saturating_add(1);
        // Nested, the host switches terminals and layouts: nobody else would
        // take what the keys asked of the session.
        if self.hardware.is_none() {
            self.desktop.take_session_asks(&mut Vec::new());
        }
        self.note_moves();
        // Ahead of the shell, which is told of it.
        self.follow_game();
        self.tell_shell();
        self.end_deaf_lockers();
        self.start_programs();
        self.heed_hiding();
        self.tell_host();
        self.heed_pointer();
    }

    /// Passes on once what each has to say; whether either has more.
    fn arrange_once(&mut self) -> bool {
        let now = self.server.shared.now;
        self.server.settle_cover(self.desktop.lock_fade());
        // A locker hears of its lock once every monitor shows the cover.
        let monitors = self.desktop.monitors().map(|m| m.number());
        self.server.lock_confirm(monitors);
        // First: what was asked is judged by whether the screen is locked
        // now, also when the lock came in the same read.
        self.desktop.set_locked(self.server.locked());
        // Windows closing from now on are kept to fade out.
        self.server.shared.remains.keep = self.desktop.animations();
        self.server.shared.popup_fades.duration = self.desktop.popup_fade();
        self.server.settle_popups();
        let moving = self.server.popups_moving() || self.server.cover_moving();
        self.desktop.heed_moves(moving);
        std::mem::swap(&mut self.wishes, &mut self.server.shared.wishes);
        let mut news = !self.wishes.is_empty();
        for wish in self.wishes.drain(..) {
            self.desktop.wish(wish, now);
        }
        for asked in self.server.shared.ipc.take_sets() {
            news = true;
            if let Err(why) = self.desktop.shell_set(&asked.name, &asked.value) {
                self.server.refuse_set(&asked, &why);
            }
        }
        news |= self.tell_monitors();
        let desktop = &self.desktop;
        if self.server.arrange_layers(|name| desktop.cover(name)) {
            news = true;
            for (name, work) in self.server.work_areas() {
                self.desktop.set_work_area(name, work);
            }
        }
        // Read once, as an overview opens: what bars do later moves nothing.
        let wanting = self.desktop.overview_wants_room();
        if let Some(room) = wanting.and_then(|c| self.server.overview_room(c)) {
            self.desktop.set_overview_room(room);
        }
        let wanting = self.desktop.pin_wants_room();
        if let Some(room) = wanting.and_then(|c| self.server.overview_room(c)) {
            self.desktop.set_pin_room(room);
        }
        self.desktop.follow_pin();
        if self.server.take_pictured() {
            self.desktop.show_previews(self.server.pictures());
        }
        self.desktop.turn_windows();
        self.desktop.take_orders(&mut self.orders);
        news |= !self.orders.is_empty();
        for order in self.orders.drain(..) {
            self.server.obey(order);
        }
        self.server.set_new_window(self.desktop.new_window_sizes());
        self.server.set_blur(self.desktop.blurs());
        let look = self.rest.look(self.desktop.applied(), news);
        self.place_windows(look);
        self.server.settle_seat();
        self.desktop.set_locked(self.server.locked());
        self.desktop.set_grabbed(self.server.grabbed());
        self.server.settle_idle();
        self.server.serve_clipboard();
        self.server.serve_foreign();
        self.aim(look == Look::Nothing);
        self.server.tell();
        // A refresh, a window leaving sight or time passing may free
        // held commits.
        let released = self.server.release_waits();
        if released {
            // What they mapped is yet to hear where it is.
            self.rest.disturb();
        }
        // Telling a client can fail it, and its windows then leave.
        released || !self.server.shared.wishes.is_empty()
    }

    /// Tells the server where each window is, and clients which monitor their
    /// surfaces are on, as far as `look` says either may have changed.
    fn place_windows(&mut self, look: Look) {
        if look == Look::All {
            for (window, rect, screen) in self.desktop.client_windows() {
                let at = (rect.loc.x, rect.loc.y);
                self.server.set_window_at(window, at, screen);
            }
        }
        if look != Look::Nothing {
            self.server.settle_places(look == Look::All);
        }
        if cfg!(debug_assertions) && look != Look::All {
            self.server.check_places(self.desktop.client_windows());
        }
    }

    /// Settles the pointer, unless it and all it may be over are `still`
    /// where they were.
    fn aim(&mut self, still: bool) {
        let at = self.desktop.pointer();
        if still && self.rest.pointer == at && self.server.shared.warp.is_none() {
            return;
        }
        self.settle_pointer();
        self.rest.pointer = self.desktop.pointer();
    }

    /// Tells the clients of the monitors as they are now, and which has the
    /// focus; whether they are others than before.
    fn tell_monitors(&mut self) -> bool {
        let version = self.desktop.monitors_version();
        let new = version != self.told_monitors;
        if new {
            self.told_monitors = version;
            let desktop = &self.desktop;
            self.server
                .retain_outputs(|name| desktop.monitors().any(|m| m.connector() == name));
            self.server
                .set_outputs(desktop.monitors().map(|m| m.output()));
        }
        let focused = self.desktop.focused_monitor();
        self.server.focus_output(focused.map(|m| m.connector()));
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Arranged often enough that nothing is left to follow.
    fn settled() -> Rest {
        let mut rest = Rest::default();
        assert_eq!(rest.look(7, false), Look::All);
        rest.rounds += 1;
        assert_eq!(rest.look(7, false), Look::Asked);
        rest.rounds += 1;
        rest
    }

    #[test]
    fn accepts_as_still_what_was_arranged_twice_with_nothing_new() {
        let mut rest = settled();
        assert_eq!(rest.look(7, false), Look::Nothing);
    }

    #[test]
    fn rejects_as_still_a_changed_layout_news_and_a_disturbance() {
        assert_eq!(settled().look(8, false), Look::All);
        assert_eq!(settled().look(7, true), Look::All);
        let mut rest = settled();
        rest.disturb();
        assert_eq!(rest.look(7, false), Look::Asked);
    }

    #[test]
    fn accepts_going_round_as_often_as_a_burst_takes() {
        let mut rest = settled();
        rest.begin();
        assert!((1..ROUNDS).all(|_| rest.goes_round()));
        assert!(!rest.unfinished());
    }

    #[test]
    fn rejects_going_round_without_end_and_leaves_the_rest_to_the_next_turn() {
        let mut rest = settled();
        rest.begin();
        let rounds = (0..).take_while(|_| rest.goes_round()).count();
        assert_eq!(rounds, ROUNDS as usize - 1);
        assert!(rest.unfinished());
        assert_eq!(rest.look(7, false), Look::Asked, "looked at again");
        rest.begin();
        assert!(!rest.unfinished());
    }

    #[test]
    fn accepts_files_as_the_same_while_nothing_closed() {
        let mut rest = Rest::default();
        rest.closed();
        assert!(!rest.same_files(Duration::ZERO));
        rest.disturb();
        assert!(rest.same_files(Duration::from_millis(999)));
    }

    #[test]
    fn rejects_files_as_the_same_after_one_closed_and_after_a_while() {
        let mut rest = Rest::default();
        rest.closed();
        assert!(!rest.same_files(Duration::ZERO));
        assert!(!rest.same_files(Duration::from_secs(1)));
        assert!(rest.same_files(Duration::from_secs(1)), "asked just now");
    }

    #[test]
    fn accepts_time_and_motion_and_rejects_a_button_as_moving_only() {
        let pointer = Event::Pointer { x: 1, y: 2 };
        assert!(moves_only(&Input::Clock(Default::default())));
        assert!(moves_only(&Input::Backend(pointer)));
        let button = Event::Button {
            code: 272,
            pressed: true,
        };
        assert!(!moves_only(&Input::Backend(button)));
        assert!(!moves_only(&Input::Due));
    }
}
