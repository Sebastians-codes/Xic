//! The windows asking for attention, and Mod+U's way through them: to the one
//! that asked longest ago, to the next at each press, and with none left back
//! to the window come from.

/// Pure, over whatever names a window.
#[derive(Debug)]
pub struct Attention<W> {
    /// Who asks and has not been looked at since, the longest asking first.
    asking: Vec<W>,
    /// The window the way started at.
    from: Option<W>,
    /// Where the last jump went: a press from anywhere else starts anew.
    at: Option<W>,
}

impl<W> Default for Attention<W> {
    fn default() -> Self {
        Attention {
            asking: Vec::new(),
            from: None,
            at: None,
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

    /// `window` has the focus: whatever it asked for, it is seen.
    pub fn seen(&mut self, window: W) {
        self.asking.retain(|&w| w != window);
    }

    pub fn closed(&mut self, window: W) {
        self.seen(window);
        self.from = self.from.filter(|&w| w != window);
    }

    /// Where the key goes from `focus`, if anywhere.
    pub fn next(&mut self, focus: Option<W>) -> Option<W> {
        if self.asking.is_empty() {
            return self.from.take();
        }
        let under_way = self.from.is_some() && focus == self.at;
        if !under_way {
            self.from = focus;
        }
        self.at = Some(self.asking.remove(0));
        self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_each_asker_once_in_the_order_they_first_asked() {
        let mut attention = Attention::default();
        for window in [1, 2, 1] {
            attention.asked(window, Some(9));
        }
        assert_eq!(attention.next(Some(9)), Some(1));
        assert_eq!(attention.next(Some(1)), Some(2));
        assert_eq!(attention.next(Some(2)), Some(9));
        assert_eq!(attention.next(Some(9)), None);
    }

    #[test]
    fn rejects_the_focused_the_seen_and_the_closed() {
        let mut attention = Attention::default();
        attention.asked(1, Some(1));
        attention.asked(2, None);
        attention.asked(3, None);
        attention.seen(2);
        attention.closed(3);
        assert_eq!(attention.next(None), None);
    }

    #[test]
    fn rejects_going_back_to_a_closed_window() {
        let mut attention = Attention::default();
        attention.asked(1, Some(9));
        assert_eq!(attention.next(Some(9)), Some(1));
        attention.closed(9);
        assert_eq!(attention.next(Some(1)), None);
    }
}
