//! Sending a window or popup what it should be: the events of one configure.

use wire::proto::xdg_toplevel::state;
use wire::proto::{xdg_popup, xdg_surface, xdg_toplevel};

use super::{Cx, Fault};
use crate::shell::{Grab, Kind, Parent, Shape, XdgId};

/// Versions of `xdg_toplevel` that know a state.
const TILED_SINCE: u32 = 2;
const SUSPENDED_SINCE: u32 = 6;
/// States are an array of words.
const MOST_STATES: usize = 8;

/// The state array for a shape, and how many bytes of it are used.
fn states(shape: Shape, version: u32) -> ([u8; MOST_STATES * 4], usize) {
    let tiled = !shape.fullscreen && !shape.floating && version >= TILED_SINCE;
    let wanted = [
        (shape.fullscreen, state::FULLSCREEN),
        (shape.activated, state::ACTIVATED),
        (tiled, state::TILED_LEFT),
        (tiled, state::TILED_RIGHT),
        (tiled, state::TILED_TOP),
        (tiled, state::TILED_BOTTOM),
        (
            shape.suspended && version >= SUSPENDED_SINCE,
            state::SUSPENDED,
        ),
    ];
    let mut bytes = [0; MOST_STATES * 4];
    let mut used = 0;
    for (_, state) in wanted.into_iter().filter(|w| w.0) {
        bytes[used..used + 4].copy_from_slice(&state.to_ne_bytes());
        used += 4;
    }
    (bytes, used)
}

impl Cx<'_> {
    /// Ends a configure sequence with a serial the client acknowledges.
    fn surface_configure(&mut self, id: XdgId) -> Result<(), Fault> {
        let serial = self.shared.next_serial();
        let Some(x) = self.resources.shell.get_mut(id) else {
            return Ok(());
        };
        x.serials.sent(serial);
        let object = x.object;
        self.send(object, |out| {
            xdg_surface::ev::configure(out, object, serial)
        })
    }

    /// Tells a configured toplevel its shape, if that is news.
    pub fn tell_toplevel(&mut self, id: XdgId) -> Result<(), Fault> {
        let Some(x) = self.resources.shell.get_mut(id) else {
            return Ok(());
        };
        // While a window is dragged, a client is asked for one size at a
        // time: the newest goes once it has drawn the last.
        if self.shared.paced && x.serials.outstanding() {
            return Ok(());
        }
        let Kind::Toplevel(t) = &mut x.kind else {
            return Ok(());
        };
        if !x.configured || t.told == Some(t.shape) {
            return Ok(());
        }
        let before = t.told.map_or((0, 0), |told| told.size);
        if before != t.shape.size {
            t.late = Some([t.committed, before]);
        }
        t.told = Some(t.shape);
        let (object, shape) = (t.object, t.shape);
        let version = self.objects.get(object).map_or(1, |o| o.version);
        let (bytes, used) = states(shape, version);
        self.send(object, |out| {
            let (width, height) = shape.size;
            xdg_toplevel::ev::configure(out, object, width, height, &bytes[..used])
        })?;
        self.surface_configure(id)
    }

    /// Places a configured popup.
    pub fn tell_popup(&mut self, id: XdgId) -> Result<(), Fault> {
        let Some(x) = self.resources.shell.get(id) else {
            return Ok(());
        };
        let Kind::Popup(p) = &x.kind else {
            return Ok(());
        };
        let (object, r) = (p.object, p.place);
        self.send(object, |out| {
            xdg_popup::ev::configure(out, object, r.x, r.y, r.width, r.height)
        })?;
        self.surface_configure(id)
    }

    /// Dismisses a popup, and first the popups opened from it.
    pub fn dismiss(&mut self, id: XdgId) -> Result<(), Fault> {
        // Popup chains are no longer than the client's surfaces are many.
        for index in 0..self.resources.shell.capacity() {
            let child = self.resources.shell.at(index).filter(|&c| {
                let x = self.resources.shell.get(c);
                x.is_some_and(|x| matches!(&x.kind, Kind::Popup(p) if p.parent == Parent::Xdg(id)))
            });
            if let Some(child) = child {
                self.dismiss(child)?;
            }
        }
        match self.resources.shell.get_mut(id).map(|x| &mut x.kind) {
            Some(Kind::Popup(p)) => {
                p.grab = Grab::Dismissed;
                let object = p.object;
                self.send(object, |out| xdg_popup::ev::popup_done(out, object))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(shape: Shape, version: u32) -> Vec<u32> {
        let (bytes, used) = states(shape, version);
        let words = bytes[..used].as_chunks::<4>().0.iter();
        words.map(|&w| u32::from_ne_bytes(w)).collect()
    }

    #[test]
    fn states_follow_the_shape_and_the_version() {
        let all = Shape {
            size: (1, 1),
            fullscreen: false,
            floating: false,
            activated: true,
            suspended: true,
        };
        assert_eq!(listed(all, 6), [4, 5, 6, 7, 8, 9]);
        assert_eq!(listed(all, 5), [4, 5, 6, 7, 8]);
        assert_eq!(listed(all, 1), [4]);
        let covering = Shape {
            fullscreen: true,
            ..Shape::default()
        };
        assert_eq!(listed(covering, 6), [2]);
        let above = Shape {
            floating: true,
            ..all
        };
        assert_eq!(listed(above, 6), [4, 9]);
    }
}
