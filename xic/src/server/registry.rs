//! The globals table and who may see what in it. One line per protocol.

use wire::proto::{Iface, xic_shell_v1};

use super::{Cx, Fault};
use crate::{config, handlers};

/// Fixed when a client connects: trusted are only those xic started itself
/// and handed a socket of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Untrusted,
    Trusted,
    /// Reached over the socket made for the screen-share portal, which the
    /// programs it starts use too: they may capture the screen, place the
    /// surfaces one chooses a part of it with and use the clipboard, no more.
    Portal,
}

/// Sets up a freshly bound object, which is already in the table: the place
/// for a global's first events.
pub type Bind = fn(&mut Cx<'_>, u32) -> Result<(), Fault>;

#[derive(Debug)]
pub struct Global {
    pub iface: Iface,
    /// The newest version we serve.
    pub version: u32,
    /// Offered to trusted clients only.
    pub privileged: bool,
    pub enabled: bool,
    pub bind: Bind,
}

impl Global {
    pub fn visible_to(&self, trust: Trust) -> bool {
        let allowed = match trust {
            Trust::Trusted => true,
            Trust::Portal => !self.privileged || PORTAL.contains(&self.iface),
            Trust::Untrusted => !self.privileged,
        };
        self.enabled && allowed
    }
}

/// The privileged globals the screen-share portal's socket offers.
const PORTAL: [Iface; 5] = [
    Iface::XicPickerV1,
    Iface::ExtOutputImageCaptureSourceManagerV1,
    Iface::ExtImageCopyCaptureManagerV1,
    Iface::ZwlrLayerShellV1,
    Iface::ExtDataControlManagerV1,
];

const fn core(iface: Iface, version: u32, bind: Bind) -> Global {
    Global {
        iface,
        version,
        privileged: false,
        enabled: true,
        bind,
    }
}

pub const GLOBALS: &[Global] = &[
    Global {
        iface: Iface::WlFixes,
        version: 1,
        privileged: false,
        enabled: config::FIXES,
        bind: handlers::wl_fixes::bind,
    },
    // Version 7 adds `get_release`, which is not served yet.
    core(Iface::WlCompositor, 6, handlers::wl_compositor::bind),
    core(Iface::WlShm, 2, handlers::wl_shm::bind),
    core(Iface::WlSubcompositor, 1, handlers::wl_subcompositor::bind),
    core(Iface::XdgWmBase, 6, handlers::xdg_wm_base::bind),
    core(
        Iface::ZxdgDecorationManagerV1,
        1,
        handlers::zxdg_decoration_manager_v1::bind,
    ),
    core(Iface::WlSeat, 8, handlers::wl_seat::bind),
    core(
        Iface::WlDataDeviceManager,
        3,
        handlers::wl_data_device_manager::bind,
    ),
    core(Iface::WpViewporter, 1, handlers::wp_viewporter::bind),
    core(
        Iface::WpFractionalScaleManagerV1,
        1,
        handlers::wp_fractional_scale_manager_v1::bind,
    ),
    core(Iface::WpPresentation, 2, handlers::wp_presentation::bind),
    core(Iface::XdgActivationV1, 1, handlers::xdg_activation_v1::bind),
    core(
        Iface::WpCursorShapeManagerV1,
        1,
        handlers::wp_cursor_shape_manager_v1::bind,
    ),
    core(
        Iface::ZwpPrimarySelectionDeviceManagerV1,
        1,
        handlers::zwp_primary_selection_device_manager_v1::bind,
    ),
    // Offered only while the renderer can sample dmabufs.
    core(
        Iface::ZwpLinuxDmabufV1,
        4,
        handlers::zwp_linux_dmabuf_v1::bind,
    ),
    core(
        Iface::WpFifoManagerV1,
        1,
        handlers::wp_fifo_manager_v1::bind,
    ),
    core(
        Iface::WpCommitTimingManagerV1,
        1,
        handlers::wp_commit_timing_manager_v1::bind,
    ),
    core(
        Iface::WpTearingControlManagerV1,
        1,
        handlers::wp_tearing_control_manager_v1::bind,
    ),
    // And only if that GPU has synchronization timelines.
    core(
        Iface::WpLinuxDrmSyncobjManagerV1,
        1,
        handlers::wp_linux_drm_syncobj_manager_v1::bind,
    ),
    core(
        Iface::ZwpPointerConstraintsV1,
        1,
        handlers::zwp_pointer_constraints_v1::bind,
    ),
    core(
        Iface::ZwpRelativePointerManagerV1,
        1,
        handlers::zwp_relative_pointer_manager_v1::bind,
    ),
    core(
        Iface::ZwpPointerGesturesV1,
        2,
        handlers::zwp_pointer_gestures_v1::bind,
    ),
    core(
        Iface::ZwpKeyboardShortcutsInhibitManagerV1,
        1,
        handlers::zwp_keyboard_shortcuts_inhibit_manager_v1::bind,
    ),
    // For the programs xic starts itself only.
    Global {
        iface: Iface::ExtSessionLockManagerV1,
        version: 1,
        privileged: true,
        enabled: config::SESSION_LOCK,
        bind: handlers::ext_session_lock_manager_v1::bind,
    },
    Global {
        iface: Iface::ZwlrLayerShellV1,
        version: 4,
        privileged: true,
        enabled: config::LAYER_SHELL,
        bind: handlers::zwlr_layer_shell_v1::bind,
    },
    core(
        Iface::ExtIdleNotifierV1,
        2,
        handlers::ext_idle_notifier_v1::bind,
    ),
    core(
        Iface::ZwpIdleInhibitManagerV1,
        1,
        handlers::zwp_idle_inhibit_manager_v1::bind,
    ),
    // xic's shell's own.
    Global {
        iface: Iface::XicShellV1,
        // All of it: nobody else writes it.
        version: xic_shell_v1::VERSION,
        privileged: true,
        enabled: config::SHELL_PROTOCOL,
        bind: handlers::xic_shell_v1::bind,
    },
    // Added last: no older global's number moves under a recording.
    Global {
        iface: Iface::ExtBackgroundEffectManagerV1,
        version: 1,
        privileged: false,
        enabled: config::BACKGROUND_EFFECT,
        bind: handlers::ext_background_effect_manager_v1::bind,
    },
    Global {
        iface: Iface::ZwlrOutputManagerV1,
        version: 4,
        privileged: true,
        enabled: config::OUTPUT_MANAGEMENT,
        bind: handlers::zwlr_output_manager_v1::bind,
    },
    core(
        Iface::ZxdgOutputManagerV1,
        3,
        handlers::zxdg_output_manager_v1::bind,
    ),
    // Whoever binds these sees the whole screen.
    Global {
        iface: Iface::ExtOutputImageCaptureSourceManagerV1,
        version: 1,
        privileged: true,
        enabled: config::SCREEN_CAPTURE,
        bind: handlers::ext_output_image_capture_source_manager_v1::bind,
    },
    Global {
        iface: Iface::ExtImageCopyCaptureManagerV1,
        version: 1,
        privileged: true,
        enabled: config::SCREEN_CAPTURE,
        bind: handlers::ext_image_copy_capture_manager_v1::bind,
    },
    // And these whatever is copied.
    Global {
        iface: Iface::ExtDataControlManagerV1,
        version: 1,
        privileged: true,
        enabled: config::DATA_CONTROL,
        bind: handlers::ext_data_control_manager_v1::bind,
    },
    core(
        Iface::WpSinglePixelBufferManagerV1,
        1,
        handlers::wp_single_pixel_buffer_manager_v1::bind,
    ),
    core(
        Iface::WpAlphaModifierV1,
        1,
        handlers::wp_alpha_modifier_v1::bind,
    ),
    core(
        Iface::WpContentTypeManagerV1,
        1,
        handlers::wp_content_type_manager_v1::bind,
    ),
    core(Iface::XdgWmDialogV1, 1, handlers::xdg_wm_dialog_v1::bind),
    core(Iface::ZxdgExporterV1, 1, handlers::zxdg_exporter_v1::bind),
    core(Iface::ZxdgImporterV1, 1, handlers::zxdg_importer_v1::bind),
    core(Iface::ZxdgExporterV2, 1, handlers::zxdg_exporter_v2::bind),
    core(Iface::ZxdgImporterV2, 1, handlers::zxdg_importer_v2::bind),
    // Whoever binds this can leave the user before a dark screen.
    Global {
        iface: Iface::ZwlrOutputPowerManagerV1,
        version: 1,
        privileged: true,
        enabled: config::OUTPUT_POWER,
        bind: handlers::zwlr_output_power_manager_v1::bind,
    },
    // This has the user pick what of the screen to capture.
    Global {
        iface: Iface::XicPickerV1,
        version: 1,
        privileged: true,
        enabled: config::SCREEN_CAPTURE,
        bind: handlers::xic_picker_v1::bind,
    },
    Global {
        iface: Iface::XicPressDragV1,
        version: 1,
        privileged: false,
        enabled: config::PRESS_DRAG,
        bind: handlers::xic_press_drag_v1::bind,
    },
    // Of use to what keeps the copies alone.
    Global {
        iface: Iface::XicCopiesV1,
        version: 1,
        privileged: true,
        enabled: true,
        bind: handlers::xic_copies_v1::bind,
    },
];

/// Where the names of outputs begin, above any the table uses: fixed, so
/// that a global added to the table renames no output, and older recordings
/// still bind what they bound.
pub const OUTPUT_NAMES: u32 = 1000;
const _: () = assert!(GLOBALS.len() < OUTPUT_NAMES as usize);

/// The globals a client may see, each with its registry name. A name is the
/// table position plus one, the same for every client.
pub fn visible(
    globals: &'static [Global],
    trust: Trust,
) -> impl Iterator<Item = (u32, &'static Global)> {
    let named = (1..).zip(globals);
    named.filter(move |(_, global)| global.visible_to(trust))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn global(privileged: bool, enabled: bool) -> Global {
        Global {
            iface: Iface::WlFixes,
            version: 1,
            privileged,
            enabled,
            bind: handlers::wl_fixes::bind,
        }
    }

    const TABLE: &[Global] = &[
        global(true, true),
        global(false, false),
        global(false, true),
    ];

    fn names(trust: Trust) -> Vec<u32> {
        visible(TABLE, trust).map(|(name, _)| name).collect()
    }

    #[test]
    fn trusted_clients_see_privileged_globals_and_names_stay_put() {
        assert_eq!(names(Trust::Trusted), [1, 3]);
        assert_eq!(names(Trust::Untrusted), [3]);
        // A privileged global the portal has no use for.
        assert_eq!(names(Trust::Portal), [3]);
    }

    #[test]
    fn the_clipboard_is_for_tools_on_a_trusted_socket_only() {
        let sees = |trust| {
            let mut all = visible(GLOBALS, trust);
            all.any(|(_, g)| g.iface == Iface::ExtDataControlManagerV1)
        };
        assert!(sees(Trust::Trusted) && sees(Trust::Portal));
        assert!(!sees(Trust::Untrusted));
    }

    #[test]
    fn every_global_is_served_at_a_version_its_interface_has() {
        for global in GLOBALS {
            assert!((1..=global.iface.version()).contains(&global.version));
        }
    }
}
