//! Where the clients' windows in sight are, found going over the layout
//! once: asking it for one window after another walks a workspace each time.

use std::cell::RefCell;

use layout::{Layout, Rect, WindowId};

use crate::desktop::bars::Bars;
use crate::server::WindowRef;

#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    window: WindowId,
    /// `None` for a window that is no client's.
    client: Option<WindowRef>,
    rect: Rect,
    /// The monitor it is on.
    screen: Rect,
    pub(super) floating: bool,
    fullscreen: bool,
}

impl Place {
    /// Without the bar over it, if it has one.
    pub(super) fn listed(self, bars: &Bars) -> Option<(WindowRef, Rect, Rect)> {
        let client = self.client?;
        let rect = bars.content(client, self.rect, self.fullscreen);
        Some((client, rect, self.screen))
    }
}

/// What the last look found, by each window's slot. Kept so that a look
/// allocates nothing, and only ever borrowed within one call.
#[derive(Default)]
pub(super) struct Places(RefCell<Vec<Option<Place>>>);

impl Places {
    /// Looks again: what `at` says holds until the layout changes.
    pub(super) fn find(&self, layout: &Layout, clients: &[(WindowId, WindowRef, u64)]) {
        let mut places = self.0.borrow_mut();
        places.clear();
        layout.each_in_sight(|sight| {
            let at = sight.window.index() as usize;
            if at >= places.len() {
                places.resize(at + 1, None);
            }
            places[at] = Some(Place {
                window: sight.window,
                client: None,
                rect: sight.rect,
                screen: sight.screen,
                floating: sight.floating,
                fullscreen: sight.fullscreen,
            });
        });
        for &(window, client, _) in clients {
            let place = places.get_mut(window.index() as usize);
            if let Some(place) = place
                .and_then(Option::as_mut)
                .filter(|p| p.window == window)
            {
                place.client = Some(client);
            }
        }
    }

    /// Where `window` was found; `None` for one out of sight.
    pub(super) fn at(&self, window: WindowId) -> Option<Place> {
        let places = self.0.borrow();
        let place = places.get(window.index() as usize).copied().flatten();
        place.filter(|p| p.window == window)
    }
}
