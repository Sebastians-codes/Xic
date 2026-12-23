//! Quiet notifications while a game is played (xic's game mode): those not
//! critical are held, and a card says afterwards how many there are.

use super::*;

/// The count's card. Senders' ids start at 1.
pub(super) const COUNT: u32 = 0;
const SHOW: &str = "show";
/// The most held: the oldest is let go beyond it.
const HELD: usize = 100;

#[derive(Default)]
pub(in crate::app) struct Quiet {
    on: bool,
    /// Oldest first.
    held: Vec<Note>,
}

fn count(held: usize) -> Note {
    let many = if held == 1 { "" } else { "s" };
    Note {
        id: COUNT,
        app: "xiq".into(),
        summary: format!("{held} notification{many} while you played"),
        body: String::new(),
        icon: NIcon::None,
        image: None,
        critical: false,
        timeout: 0,
        actions: vec![(SHOW.into(), "Show".into())],
    }
}

impl AppState {
    pub(in crate::app) fn set_quiet(&mut self, on: bool) {
        if std::mem::replace(&mut self.quiet.on, on) == on {
            return;
        }
        if on {
            self.take_count_away();
        } else if !self.quiet.held.is_empty() {
            self.show_note(count(self.quiet.held.len()));
            self.dirty_notes();
        }
    }

    /// Nothing of ours is to lie over the game. Those held stay so, but for a
    /// card that was dismissed and had not rolled up yet.
    fn take_count_away(&mut self) {
        let Some(at) = self.notes.iter().position(|c| c.note.id == COUNT) else { return };
        let card = self.notes.remove(at);
        if card.out {
            self.card_gone(COUNT, card.reason);
        }
        self.collapse_notes();
        self.dirty_notes();
    }

    /// A sender's notification came: held while quiet, unless it is critical
    /// or changes a card that is up already.
    pub(super) fn heard_note(&mut self, note: Note) {
        let up = self.notes.iter().any(|c| c.note.id == note.id && !c.out);
        if !self.quiet.on || note.critical || up {
            // One that was held and now has to be seen is held no more.
            if self.quiet.held.iter().any(|held| held.id == note.id) {
                self.quiet.held.retain(|held| held.id != note.id);
                self.recount();
            }
            return self.show_note(note);
        }
        if let Some(held) = self.quiet.held.iter_mut().find(|held| held.id == note.id) {
            *held = note;
            return;
        }
        if self.quiet.held.len() == HELD {
            let gone = self.quiet.held.remove(0);
            self.tell_closed(gone.id, Reason::Expired);
        }
        self.quiet.held.push(note);
        self.recount();
    }

    /// The sender closed one that may be held.
    pub(super) fn close_held(&mut self, id: u32) {
        if let Some(at) = self.quiet.held.iter().position(|held| held.id == id) {
            self.quiet.held.remove(at);
            self.tell_closed(id, Reason::Closed);
            self.recount();
        }
    }

    /// Has the count's card, where it is up, say what is held now.
    fn recount(&mut self) {
        let held = self.quiet.held.len();
        let Some(card) = self.notes.iter_mut().find(|c| c.note.id == COUNT && !c.out) else { return };
        if held == 0 {
            // At once, also with cards below it.
            (card.out, card.reason) = (true, Reason::Dismissed);
            card.ext.to(0.0);
            self.dirty_notes();
        } else if card.note.summary != count(held).summary {
            self.show_note(count(held));
        }
    }

    /// The count's button: as many of those held as there is room for.
    pub(super) fn show_held(&mut self) {
        let many = self.quiet.held.len().min(MAX - 1);
        for note in self.quiet.held.drain(..many).collect::<Vec<_>>() {
            self.show_note(note);
        }
        self.recount();
        self.dirty_notes();
    }

    /// A card is gone. The count's takes those held with it.
    pub(super) fn card_gone(&mut self, id: u32, why: Reason) {
        if id != COUNT {
            return self.tell_closed(id, why);
        }
        for note in std::mem::take(&mut self.quiet.held) {
            self.tell_closed(note.id, why);
        }
    }

    fn tell_closed(&self, id: u32, why: Reason) {
        if let Some(n) = self.notifier.as_ref() {
            n.closed(id, why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, critical: bool) -> Note {
        Note { id, app: "t".into(), summary: format!("n{id}"), body: String::new(), icon: NIcon::None, image: None, critical, timeout: 60_000, actions: Vec::new() }
    }

    fn app() -> AppState {
        let p = || crate::ui::render::font::Painter::new(N::MONO_FONTS[0]).unwrap();
        AppState { runner: None, fonts: Some(FontSet::new(p(), p())), ..Default::default() }
    }

    fn up(a: &AppState) -> Vec<&str> {
        a.notes.iter().filter(|c| !c.out && !c.expired).map(|c| c.note.summary.as_str()).collect()
    }

    fn settle(a: &mut AppState) {
        for _ in 0..60 {
            a.step_notes(1.0 / 60.0);
        }
    }

    /// Played a game during which these came, by id.
    fn played(ids: &[u32]) -> AppState {
        let mut a = app();
        a.set_quiet(true);
        for &id in ids {
            a.heard_note(note(id, false));
        }
        a.set_quiet(false);
        a
    }

    #[test]
    fn quiet_holds_all_but_the_critical_and_counts_them_afterwards() {
        let mut a = app();
        a.set_quiet(true);
        a.heard_note(note(1, false));
        a.heard_note(note(2, true));
        a.heard_note(note(3, false));
        a.heard_note(note(3, false));
        assert_eq!(up(&a), ["n2"]);
        a.set_quiet(false);
        assert_eq!(up(&a), ["n2", "2 notifications while you played"]);
        assert_eq!(up(&played(&[4])), ["1 notification while you played"]);
        assert!(up(&played(&[])).is_empty());
    }

    #[test]
    fn the_count_is_taken_away_while_a_game_is_played_again_and_keeps_its_own() {
        let mut a = played(&[1]);
        a.set_quiet(true);
        assert!(a.notes.is_empty(), "nothing over the game");
        a.heard_note(note(2, false));
        settle(&mut a);
        assert!(a.notes.is_empty());
        a.set_quiet(false);
        assert_eq!(up(&a), ["2 notifications while you played"]);
    }

    #[test]
    fn a_count_dismissed_just_before_a_game_takes_none_of_the_game_s() {
        let mut a = played(&[1, 2]);
        a.pop_note_named("", 0);
        a.set_quiet(true);
        a.heard_note(note(3, false));
        settle(&mut a);
        a.set_quiet(false);
        assert_eq!(up(&a), ["1 notification while you played"]);
    }

    #[test]
    fn a_card_already_up_is_updated_in_place() {
        let mut a = app();
        a.heard_note(note(1, false));
        a.set_quiet(true);
        a.heard_note(Note { summary: "more".into(), ..note(1, false) });
        assert_eq!(up(&a), ["more"]);
    }

    #[test]
    fn the_count_s_button_shows_them() {
        let mut a = played(&[1, 2]);
        a.note_action_named("", 0, 0);
        settle(&mut a);
        assert_eq!(up(&a), ["n1", "n2"]);
    }

    #[test]
    fn more_than_there_is_room_for_are_shown_in_turns() {
        let ids: Vec<u32> = (1..=MAX as u32 + 2).collect();
        let mut a = played(&ids);
        a.note_action_named("", 0, 0);
        assert_eq!(up(&a).len(), MAX);
        assert_eq!(up(&a)[0], "3 notifications while you played");
        a.note_action_named("", 0, 0);
        settle(&mut a);
        assert!(up(&a).contains(&"n12") && !up(&a).iter().any(|s| s.ends_with("while you played")));
    }

    #[test]
    fn a_dismissed_count_takes_them_along() {
        let mut a = played(&[1, 2]);
        a.pop_note_named("", 0);
        settle(&mut a);
        assert!(a.notes.is_empty() && a.quiet.held.is_empty());
    }

    #[test]
    fn one_its_sender_closes_is_counted_no_more() {
        let mut a = app();
        a.set_quiet(true);
        a.heard_note(note(1, false));
        a.heard_note(note(2, false));
        a.close_held(1);
        a.set_quiet(false);
        assert_eq!(up(&a), ["1 notification while you played"]);
        a.close_held(2);
        settle(&mut a);
        assert!(a.notes.is_empty());
    }
}
