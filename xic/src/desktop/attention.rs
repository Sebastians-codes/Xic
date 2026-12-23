//! The windows asking for attention, and Mod+U's way through them: to the one
//! that asked longest ago, to the next at each press, and with none left back
//! to the window come from.

/// Pure, over whatever names a window.
#[derive(Debug)]
pub struct Attention<W> {
    /// Who asks and has not been looked at since, the longest asking first.
    asking: Vec<W>,
    /// Under way from the first jump until the way back, or until the user
    /// goes elsewhere.
    way: Option<Way<W>>,
}

#[derive(Debug)]
struct Way<W> {
    /// The window it started on, if one had the focus and is still open.
    from: Option<W>,
    /// Where the focus is as long as the user stays: the last jump's window,
    /// or what it fell to as that one closed.
    at: Option<W>,
}

impl<W> Default for Attention<W> {
    fn default() -> Self {
        Attention {
            asking: Vec::new(),
            way: None,
        }
    }
}

impl<W: Copy + PartialEq> Attention<W> {
    /// `window` asks. The focused one is being looked at already.
    pub fn asked(&mut self, window: W, focus: Option<W>) {
        if focus != Some(window) && !self.asking.contains(&window) {
            self.asking.push(window);
        }
    }

    /// Something was done that left the focus on `focus`, and `closed` shut.
    /// Whatever has the focus is seen.
    pub fn did(&mut self, focus: Option<W>, closed: Option<W>) {
        self.asking
            .retain(|&w| Some(w) != focus && Some(w) != closed);
        let Some(way) = &mut self.way else {
            return;
        };
        way.from = way.from.filter(|&w| Some(w) != closed);
        if way.at == focus {
            return;
        }
        // The window the user was at closing is no going elsewhere.
        match closed.is_some() && way.at == closed {
            true => way.at = focus,
            false => self.way = None,
        }
    }

    /// Where the key goes from `focus`, if anywhere.
    pub fn next(&mut self, focus: Option<W>) -> Option<W> {
        if self.asking.is_empty() {
            return self.way.take()?.from;
        }
        let from = self.way.take().map_or(focus, |way| way.from);
        let at = Some(self.asking.remove(0));
        self.way = Some(Way { from, at });
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Window 9 focused, `asking` asking.
    fn asked(asking: &[u8]) -> Attention<u8> {
        let mut attention = Attention::default();
        for &window in asking {
            attention.asked(window, Some(9));
        }
        attention
    }

    fn jump(attention: &mut Attention<u8>, focus: u8) -> Option<u8> {
        let to = attention.next(Some(focus));
        if to.is_some() {
            attention.did(to, None);
        }
        to
    }

    #[test]
    fn accepts_each_asker_once_in_the_order_they_first_asked() {
        let mut attention = asked(&[1, 2, 1]);
        assert_eq!(jump(&mut attention, 9), Some(1));
        assert_eq!(jump(&mut attention, 1), Some(2));
        assert_eq!(jump(&mut attention, 2), Some(9));
        assert_eq!(jump(&mut attention, 9), None);
    }

    #[test]
    fn rejects_the_focused_the_seen_and_the_closed() {
        let mut attention = asked(&[9, 2, 3]);
        attention.did(Some(2), Some(3));
        assert_eq!(attention.next(Some(2)), None);
    }

    #[test]
    fn accepts_the_way_on_past_a_closed_window() {
        let mut attention = asked(&[1, 2]);
        assert_eq!(jump(&mut attention, 9), Some(1));
        attention.did(Some(5), Some(1));
        assert_eq!(jump(&mut attention, 5), Some(2));
        assert_eq!(jump(&mut attention, 2), Some(9));
    }

    #[test]
    fn rejects_the_way_back_after_going_elsewhere_or_to_a_closed_start() {
        let mut attention = asked(&[1]);
        assert_eq!(jump(&mut attention, 9), Some(1));
        attention.did(Some(5), None);
        attention.did(Some(1), None);
        assert_eq!(attention.next(Some(1)), None);
        let mut attention = asked(&[1]);
        assert_eq!(jump(&mut attention, 9), Some(1));
        attention.did(Some(1), Some(9));
        assert_eq!(attention.next(Some(1)), None);
    }
}
