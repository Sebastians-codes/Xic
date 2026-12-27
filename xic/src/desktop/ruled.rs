//! Clients' windows coming into the layout, as they ask and the window rules
//! say.

use layout::{Action, Change, Dest, MonitorId, Opening, Size, WindowId, WorkspaceId};

use super::Desktop;
use crate::rules::Set;
use crate::server::{About, WindowRef, Wish};

fn dest(set: &Set) -> Option<Dest> {
    let workspace = |n: u8| Dest::Workspace(WorkspaceId(usize::from(n).saturating_sub(1)));
    let monitor = |(make, model, serial)| Dest::Monitor(MonitorId::new(make, model, serial));
    set.workspace
        .map(workspace)
        .or_else(|| set.monitor.map(monitor))
}

fn size((w, h): (i32, i32)) -> Size {
    Size { w, h }
}

impl Desktop {
    /// Takes a client's window into the layout; whether it came back to a
    /// place it had before a restart, which goes before what rules say.
    pub(super) fn arrive(&mut self, window: WindowRef, fullscreen: bool, about: About) -> bool {
        self.clients.arriving = Some((window, about.app));
        let set = about.set;
        self.clients.bars.rule(window, set.titlebar);
        self.clients.bars.owns(window, about.own_bar);
        let floats = set.floats(about.dialog).then_some(true);
        self.clients.opens.by_itself(window, floats.or(set.float));
        let fullscreen = set.fullscreen.unwrap_or(fullscreen);
        let returned = self.come_back(window, &about);
        if !returned {
            self.open(window, &about, fullscreen);
        }
        if let Some(opened) = self.clients.window(window) {
            self.limit(opened, about.min, about.max);
        }
        if fullscreen {
            self.wish(Wish::Fullscreen { window, on: true }, self.now);
        }
        returned
    }

    fn open(&mut self, client: WindowRef, about: &About, fullscreen: bool) {
        let set = &about.set;
        let parent = about.parent.and_then(|p| self.clients.window(p));
        // Where all windows float, one that covers the screen as it opens
        // floats once it stops.
        let all = self.clients.opens.floats(self.opens_on(dest(set), parent));
        let float = (all || !fullscreen) && set.floats(about.dialog || all);
        let asked = size(set.size.unwrap_or(about.size));
        let asked = self.opening_with_bar(asked, client);
        self.apply(match (set.arranges(), float) {
            (true, _) => Action::Open(Opening {
                float,
                size: asked,
                place: set.place,
                parent: parent.filter(|_| float),
                on: dest(set),
                focus: set.focus.unwrap_or(true),
            }),
            (false, true) => Action::OpenFloating {
                parent,
                size: asked,
            },
            (false, false) => Action::OpenWindow,
        });
    }

    /// Rules match an open window late; it keeps the focus it has or lacks.
    pub(super) fn ruled(&mut self, client: WindowRef, set: Set) {
        if self.clients.settling.ruled(client, set) {
            return;
        }
        let Some(window) = self.clients.window(client) else {
            return;
        };
        self.rule_bar(client, set.titlebar);
        let placed = set.size.is_some() || set.place.is_some();
        let with_bar = |s| self.opening_with_bar(size(s), client);
        let to = Change {
            float: set.float.or(placed.then_some(true)),
            size: set.size.map(with_bar),
            place: set.place,
            on: dest(&set),
        };
        if to.float.is_some() {
            self.clients.opens.by_itself(client, to.float);
        }
        self.apply(Action::Change { window, to });
        if let Some(on) = set.fullscreen {
            self.apply(Action::SetFullscreen { window, on });
        }
    }

    pub(super) fn limit(&mut self, window: WindowId, min: (i32, i32), max: (i32, i32)) {
        let Some(client) = self.clients.of(window) else {
            return;
        };
        // None stays none.
        let (min, max) = (size(min), size(max));
        let [min, max] = [min, max].map(|s| self.opening_with_bar(s, client));
        self.apply(Action::SetLimits { window, min, max });
    }
}
