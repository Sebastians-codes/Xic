//! Surfaces shown fainter as a whole (`wp_alpha_modifier_v1`): the compositor
//! mixes the picture it has, so that a panel fades at every refresh of the
//! screen without one more being drawn. What is blurred behind it fades with
//! it on xic.

use std::time::Instant;

use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_surface_v1::WpAlphaModifierSurfaceV1;
use wayland_protocols::wp::alpha_modifier::v1::client::wp_alpha_modifier_v1::WpAlphaModifierV1;

use super::surface::Surf;
use super::{AppState, Change};

/// The faintest a surface is made: of one that cannot be seen at all a
/// compositor may never say that its next frame is due.
const FAINTEST: f32 = 0.004;

/// The factor `strength` (0 to 1) is to the protocol.
fn factor(strength: f32) -> u32 {
    (f64::from(strength.clamp(FAINTEST, 1.0)) * f64::from(u32::MAX)).round() as u32
}

impl Surf {
    /// Has all of the surface shown so strongly, 0 to 1, from its next commit
    /// on; whether that is another strength than before. Never, without `by`:
    /// the compositor does not have it.
    pub(super) fn veil(&mut self, by: Option<&WpAlphaModifierV1>, qh: &QueueHandle<AppState>, strength: f32) -> bool {
        let wanted = factor(strength);
        let (Some(by), Some(surface)) = (by, self.surface.as_ref()) else { return false };
        // (One that never faded needs no object for it.)
        if self.veiled.as_ref().map_or(u32::MAX, |(_, f)| *f) == wanted {
            return false;
        }
        let object = self.veiled.take().map_or_else(|| by.get_surface(surface, qh, ()), |(object, _)| object);
        object.set_multiplier(wanted);
        self.veiled = Some((object, wanted));
        true
    }

    /// Shows what was asked of the surface since its last commit, with the
    /// picture it has.
    pub(super) fn recommit(&mut self, qh: &QueueHandle<AppState>, id: u32) {
        let Some(surface) = &self.surface else { return };
        if self.frame_cb.is_none() {
            self.frame_cb = Some(surface.frame(qh, id));
        }
        self.frame_at = Some(Instant::now());
        surface.commit();
        self.change = if self.settled() { Change::Nothing } else { Change::Full };
    }
}

impl Dispatch<WpAlphaModifierV1, ()> for AppState {
    fn event(_: &mut Self, _: &WpAlphaModifierV1, _: <WpAlphaModifierV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WpAlphaModifierSurfaceV1, ()> for AppState {
    fn event(_: &mut Self, _: &WpAlphaModifierSurfaceV1, _: <WpAlphaModifierSurfaceV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_is_never_asked_to_be_quite_invisible() {
        assert_eq!(factor(1.0), u32::MAX);
        assert_eq!(factor(7.0), u32::MAX);
        assert_eq!(factor(0.5), 1 << 31);
        assert!(factor(0.0) > u32::MAX / 255, "a level of 8 bits is left");
        assert!(factor(0.0) < u32::MAX / 100);
    }
}
