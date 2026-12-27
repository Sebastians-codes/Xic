//! Window rules: which windows a rule of `config::RULES` speaks of, and what
//! it says. Pure; looked up when a window maps, and once more if its app id
//! or title comes late. Applying them is the desktop's and the renderer's.

use crate::config::Home;

/// One rule: what a window has to be like, and what is then set. What is
/// unset matches anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    /// The whole app id or title, or a pattern where `*` stands for any text.
    pub app_id: Option<&'static str>,
    pub title: Option<&'static str>,
    /// Floats by itself: a dialog, or a window of one size.
    pub dialog: Option<bool>,
    /// Comes from `xwayland-satellite`.
    pub x11: Option<bool>,
    pub set: Set,
}

/// What rules set of a window; unset leaves it as it would be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Set {
    pub float: Option<bool>,
    /// Of a float, in logical pixels. It and `place` float a window that
    /// `float` says nothing of.
    pub size: Option<(i32, i32)>,
    /// Of a float, in hundredths of the room it leaves on the work area:
    /// `(100, 100)` is the bottom right corner.
    pub place: Option<(u8, u8)>,
    /// From 1, as the keys count them.
    pub workspace: Option<u8>,
    /// Open on what this monitor shows; `workspace` goes before it.
    pub monitor: Option<Home>,
    pub fullscreen: Option<bool>,
    /// In hundredths, focused or not.
    pub opacity: Option<u8>,
    /// Whether it takes the focus as it opens.
    pub focus: Option<bool>,
    /// Black in what screen shares and screenshots see.
    pub hidden_from_shares: Option<bool>,
    /// A game, or not one, whatever the window says it shows.
    pub game: Option<bool>,
    /// Not opened again after a restart if it says no.
    pub reopen: Option<bool>,
    /// Without a titlebar if it says no, where windows have them.
    pub titlebar: Option<bool>,
}

impl Rule {
    pub const ANY: Rule = Rule {
        app_id: None,
        title: None,
        dialog: None,
        x11: None,
        set: Set::NONE,
    };

    fn matches(&self, facts: &Facts<'_>) -> bool {
        let text = |pattern: Option<&str>, text| pattern.is_none_or(|p| fits(p, text));
        text(self.app_id, facts.app_id)
            && text(self.title, facts.title)
            && self.dialog.is_none_or(|d| d == facts.dialog)
            && self.x11.is_none_or(|x| x == facts.x11)
    }
}

impl Set {
    pub const NONE: Set = Set {
        float: None,
        size: None,
        place: None,
        workspace: None,
        monitor: None,
        fullscreen: None,
        opacity: None,
        focus: None,
        hidden_from_shares: None,
        game: None,
        reopen: None,
        titlebar: None,
    };

    /// Whether a window that is or is not a `dialog` floats.
    pub fn floats(&self, dialog: bool) -> bool {
        let placed = self.size.is_some() || self.place.is_some();
        self.float.unwrap_or(dialog || placed)
    }

    /// Whether it says anything of where a window opens or what of it has the
    /// focus.
    /// Whether it names where the window goes, which may be out of sight.
    pub fn sends(&self) -> bool {
        self.workspace.is_some() || self.monitor.is_some()
    }

    pub fn arranges(&self) -> bool {
        let at = self.workspace.is_some() || self.monitor.is_some() || self.focus.is_some();
        at || self.float.is_some() || self.size.is_some() || self.place.is_some()
    }

    /// This, with what `later` sets over it.
    #[must_use]
    pub fn under(self, later: Set) -> Set {
        Set {
            float: later.float.or(self.float),
            size: later.size.or(self.size),
            place: later.place.or(self.place),
            workspace: later.workspace.or(self.workspace),
            monitor: later.monitor.or(self.monitor),
            fullscreen: later.fullscreen.or(self.fullscreen),
            opacity: later.opacity.or(self.opacity),
            focus: later.focus.or(self.focus),
            hidden_from_shares: later.hidden_from_shares.or(self.hidden_from_shares),
            game: later.game.or(self.game),
            reopen: later.reopen.or(self.reopen),
            titlebar: later.titlebar.or(self.titlebar),
        }
    }
}

/// What a window says of itself.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub app_id: &'a str,
    pub title: &'a str,
    pub dialog: bool,
    pub x11: bool,
}

/// The most rules looked at: what matched is a bit each.
pub const MOST_RULES: usize = 64;

/// Which rules matched, the first the lowest bit, and what they set together:
/// of two that set the same thing, the later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Matched {
    pub which: u64,
    pub set: Set,
}

impl Matched {
    pub fn of(rules: &[Rule], facts: &Facts<'_>) -> Matched {
        let mut matched = Matched::default();
        for (at, rule) in rules.iter().enumerate().take(MOST_RULES) {
            if rule.matches(facts) {
                matched.which |= 1 << at;
                matched.set = matched.set.under(rule.set);
            }
        }
        matched
    }

    /// Takes in what `now` matched beyond this; what those set, if any did.
    pub fn and(&mut self, rules: &[Rule], now: Matched) -> Option<Set> {
        let fresh = now.which & !self.which;
        let new = rules.iter().enumerate().take(MOST_RULES);
        let new = new.filter(|(at, _)| fresh & (1 << at) != 0);
        let set = new.fold(Set::NONE, |set, (_, rule)| set.under(rule.set));
        self.which |= fresh;
        self.set = self.set.under(set);
        (fresh != 0).then_some(set)
    }

    /// The numbers of the rules that matched, from 1.
    pub fn numbers(&self) -> impl Iterator<Item = usize> {
        let which = self.which;
        (0..MOST_RULES)
            .filter(move |at| which & (1 << at) != 0)
            .map(|at| at + 1)
    }
}

/// Whether `text` is what `pattern` says, `*` standing for any text.
fn fits(pattern: &str, text: &str) -> bool {
    let Some((first, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(mut text) = text.strip_prefix(first) else {
        return false;
    };
    // Each part between stars where it comes first; the last at the end.
    let (middle, last) = match rest.rsplit_once('*') {
        Some((middle, last)) => (Some(middle), last),
        None => (None, rest),
    };
    for part in middle.into_iter().flat_map(|m| m.split('*')) {
        let Some(at) = text.find(part) else {
            return false;
        };
        text = &text[at + part.len()..];
    }
    text.ends_with(last)
}

#[cfg(test)]
mod tests;
