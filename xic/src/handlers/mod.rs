//! What each request does, one file per protocol interface. This file only
//! routes: it parses a request with the generated code, calls its handler and
//! destroys the object after a destructor.

pub mod ext_background_effect_manager_v1;
pub mod ext_background_effect_surface_v1;
pub mod ext_data_control_device_v1;
pub mod ext_data_control_manager_v1;
pub mod ext_data_control_offer_v1;
pub mod ext_data_control_source_v1;
pub mod ext_idle_notification_v1;
pub mod ext_idle_notifier_v1;
pub mod ext_image_capture_source_v1;
pub mod ext_image_copy_capture_cursor_session_v1;
pub mod ext_image_copy_capture_frame_v1;
pub mod ext_image_copy_capture_manager_v1;
pub mod ext_image_copy_capture_session_v1;
pub mod ext_output_image_capture_source_manager_v1;
pub mod ext_session_lock_manager_v1;
pub mod ext_session_lock_surface_v1;
pub mod ext_session_lock_v1;
pub(crate) mod foreign;
pub mod wl_buffer;
pub mod wl_callback;
pub mod wl_compositor;
pub mod wl_data_device;
pub mod wl_data_device_manager;
pub mod wl_data_offer;
pub mod wl_data_source;
pub mod wl_display;
pub mod wl_fixes;
pub mod wl_keyboard;
pub mod wl_output;
pub mod wl_pointer;
pub mod wl_region;
pub mod wl_registry;
pub mod wl_seat;
pub mod wl_shm;
pub mod wl_shm_pool;
pub mod wl_subcompositor;
pub mod wl_subsurface;
pub mod wl_surface;
pub mod wp_alpha_modifier_surface_v1;
pub mod wp_alpha_modifier_v1;
pub mod wp_commit_timer_v1;
pub mod wp_commit_timing_manager_v1;
pub mod wp_content_type_manager_v1;
pub mod wp_content_type_v1;
pub mod wp_cursor_shape_device_v1;
pub mod wp_cursor_shape_manager_v1;
pub mod wp_fifo_manager_v1;
pub mod wp_fifo_v1;
pub mod wp_fractional_scale_manager_v1;
pub mod wp_fractional_scale_v1;
pub mod wp_linux_drm_syncobj_manager_v1;
pub mod wp_linux_drm_syncobj_surface_v1;
pub mod wp_linux_drm_syncobj_timeline_v1;
pub mod wp_presentation;
pub mod wp_single_pixel_buffer_manager_v1;
pub mod wp_tearing_control_manager_v1;
pub mod wp_tearing_control_v1;
pub mod wp_viewport;
pub mod wp_viewporter;
pub mod xdg_activation_token_v1;
pub mod xdg_activation_v1;
pub mod xdg_dialog_v1;
pub mod xdg_popup;
pub mod xdg_positioner;
pub mod xdg_surface;
pub mod xdg_toplevel;
pub mod xdg_wm_base;
pub mod xdg_wm_dialog_v1;
pub mod xic_copies_v1;
pub mod xic_pick_v1;
pub mod xic_picker_v1;
pub mod xic_press_drag_v1;
pub mod xic_shell_v1;
pub mod zwlr_layer_shell_v1;
pub mod zwlr_layer_surface_v1;
pub mod zwlr_output_configuration_head_v1;
pub mod zwlr_output_configuration_v1;
pub mod zwlr_output_head_v1;
pub mod zwlr_output_manager_v1;
pub mod zwlr_output_mode_v1;
pub mod zwlr_output_power_manager_v1;
pub mod zwlr_output_power_v1;
pub mod zwp_confined_pointer_v1;
pub mod zwp_idle_inhibit_manager_v1;
pub mod zwp_idle_inhibitor_v1;
pub mod zwp_keyboard_shortcuts_inhibit_manager_v1;
pub mod zwp_keyboard_shortcuts_inhibitor_v1;
pub mod zwp_linux_buffer_params_v1;
pub mod zwp_linux_dmabuf_feedback_v1;
pub mod zwp_linux_dmabuf_v1;
pub mod zwp_locked_pointer_v1;
pub mod zwp_pointer_constraints_v1;
pub mod zwp_pointer_gesture_hold_v1;
pub mod zwp_pointer_gesture_pinch_v1;
pub mod zwp_pointer_gesture_swipe_v1;
pub mod zwp_pointer_gestures_v1;
pub mod zwp_primary_selection_device_manager_v1;
pub mod zwp_primary_selection_device_v1;
pub mod zwp_primary_selection_offer_v1;
pub mod zwp_primary_selection_source_v1;
pub mod zwp_relative_pointer_manager_v1;
pub mod zwp_relative_pointer_v1;
pub mod zxdg_decoration_manager_v1;
pub mod zxdg_exported_v1;
pub mod zxdg_exported_v2;
pub mod zxdg_exporter_v1;
pub mod zxdg_exporter_v2;
pub mod zxdg_imported_v1;
pub mod zxdg_imported_v2;
pub mod zxdg_importer_v1;
pub mod zxdg_importer_v2;
pub mod zxdg_output_manager_v1;
pub mod zxdg_output_v1;
pub mod zxdg_toplevel_decoration_v1;

use wire::conn::Message;
use wire::proto::{self, Iface};

use crate::server::{Cx, Fault, Object};

pub fn request(
    cx: &mut Cx<'_>,
    id: u32,
    object: Object,
    message: &mut Message<'_>,
) -> Result<(), Fault> {
    macro_rules! route {
        ($interface:ident) => {{
            let request = proto::$interface::Request::parse(message.opcode, &mut message.args)
                .map_err(|_| Fault::invalid_method(id, "malformed request"))?;
            let last = request.is_destructor();
            $interface::request(cx, id, object, request)?;
            if last {
                cx.destroy(id)?;
            }
            Ok(())
        }};
    }
    match object.iface {
        Iface::WlDisplay => route!(wl_display),
        Iface::WlRegistry => route!(wl_registry),
        Iface::WlFixes => route!(wl_fixes),
        Iface::WlCompositor => route!(wl_compositor),
        Iface::WlSurface => route!(wl_surface),
        Iface::WlRegion => route!(wl_region),
        Iface::WlShm => route!(wl_shm),
        Iface::WlShmPool => route!(wl_shm_pool),
        Iface::WlBuffer => route!(wl_buffer),
        Iface::WlSubcompositor => route!(wl_subcompositor),
        Iface::WlSubsurface => route!(wl_subsurface),
        Iface::XdgWmBase => route!(xdg_wm_base),
        Iface::XdgPositioner => route!(xdg_positioner),
        Iface::XdgSurface => route!(xdg_surface),
        Iface::XdgToplevel => route!(xdg_toplevel),
        Iface::XdgPopup => route!(xdg_popup),
        Iface::ZxdgDecorationManagerV1 => route!(zxdg_decoration_manager_v1),
        Iface::ZxdgToplevelDecorationV1 => route!(zxdg_toplevel_decoration_v1),
        Iface::WlSeat => route!(wl_seat),
        Iface::XicShellV1 => route!(xic_shell_v1),
        Iface::XicPickerV1 => route!(xic_picker_v1),
        Iface::XicCopiesV1 => route!(xic_copies_v1),
        Iface::XicPickV1 => route!(xic_pick_v1),
        Iface::XicPressDragV1 => route!(xic_press_drag_v1),
        Iface::ExtIdleNotifierV1 => route!(ext_idle_notifier_v1),
        Iface::ExtImageCaptureSourceV1 => {
            route!(ext_image_capture_source_v1)
        }
        Iface::ExtImageCopyCaptureCursorSessionV1 => {
            route!(ext_image_copy_capture_cursor_session_v1)
        }
        Iface::ExtImageCopyCaptureFrameV1 => {
            route!(ext_image_copy_capture_frame_v1)
        }
        Iface::ExtDataControlManagerV1 => route!(ext_data_control_manager_v1),
        Iface::ExtDataControlDeviceV1 => route!(ext_data_control_device_v1),
        Iface::ExtDataControlSourceV1 => route!(ext_data_control_source_v1),
        Iface::ExtDataControlOfferV1 => route!(ext_data_control_offer_v1),
        Iface::ExtImageCopyCaptureManagerV1 => {
            route!(ext_image_copy_capture_manager_v1)
        }
        Iface::ExtImageCopyCaptureSessionV1 => {
            route!(ext_image_copy_capture_session_v1)
        }
        Iface::ExtOutputImageCaptureSourceManagerV1 => {
            route!(ext_output_image_capture_source_manager_v1)
        }
        Iface::ExtIdleNotificationV1 => route!(ext_idle_notification_v1),
        Iface::ZwpIdleInhibitManagerV1 => route!(zwp_idle_inhibit_manager_v1),
        Iface::ZwpIdleInhibitorV1 => route!(zwp_idle_inhibitor_v1),
        Iface::ZwlrLayerShellV1 => route!(zwlr_layer_shell_v1),
        Iface::ZwlrLayerSurfaceV1 => route!(zwlr_layer_surface_v1),
        Iface::ZwlrOutputManagerV1 => route!(zwlr_output_manager_v1),
        Iface::ZxdgOutputManagerV1 => route!(zxdg_output_manager_v1),
        Iface::ZxdgOutputV1 => route!(zxdg_output_v1),
        Iface::ZwlrOutputHeadV1 => route!(zwlr_output_head_v1),
        Iface::ZwlrOutputModeV1 => route!(zwlr_output_mode_v1),
        Iface::ZwlrOutputPowerManagerV1 => route!(zwlr_output_power_manager_v1),
        Iface::ZwlrOutputPowerV1 => route!(zwlr_output_power_v1),
        Iface::ZwlrOutputConfigurationV1 => route!(zwlr_output_configuration_v1),
        Iface::ZwlrOutputConfigurationHeadV1 => route!(zwlr_output_configuration_head_v1),
        Iface::ExtSessionLockManagerV1 => route!(ext_session_lock_manager_v1),
        Iface::ExtSessionLockV1 => route!(ext_session_lock_v1),
        Iface::ExtSessionLockSurfaceV1 => route!(ext_session_lock_surface_v1),
        Iface::ZwpPointerConstraintsV1 => route!(zwp_pointer_constraints_v1),
        Iface::ZwpLockedPointerV1 => route!(zwp_locked_pointer_v1),
        Iface::ZwpConfinedPointerV1 => route!(zwp_confined_pointer_v1),
        Iface::ZwpRelativePointerManagerV1 => route!(zwp_relative_pointer_manager_v1),
        Iface::ZwpRelativePointerV1 => route!(zwp_relative_pointer_v1),
        Iface::ZwpPointerGesturesV1 => route!(zwp_pointer_gestures_v1),
        Iface::ZwpPointerGestureSwipeV1 => route!(zwp_pointer_gesture_swipe_v1),
        Iface::ZwpPointerGesturePinchV1 => route!(zwp_pointer_gesture_pinch_v1),
        Iface::ZwpPointerGestureHoldV1 => route!(zwp_pointer_gesture_hold_v1),
        Iface::ZwpKeyboardShortcutsInhibitManagerV1 => {
            route!(zwp_keyboard_shortcuts_inhibit_manager_v1)
        }
        Iface::ZwpKeyboardShortcutsInhibitorV1 => route!(zwp_keyboard_shortcuts_inhibitor_v1),
        Iface::WpSinglePixelBufferManagerV1 => {
            route!(wp_single_pixel_buffer_manager_v1)
        }
        Iface::WpAlphaModifierV1 => route!(wp_alpha_modifier_v1),
        Iface::WpAlphaModifierSurfaceV1 => route!(wp_alpha_modifier_surface_v1),
        Iface::WpContentTypeManagerV1 => route!(wp_content_type_manager_v1),
        Iface::WpContentTypeV1 => route!(wp_content_type_v1),
        Iface::XdgWmDialogV1 => route!(xdg_wm_dialog_v1),
        Iface::XdgDialogV1 => route!(xdg_dialog_v1),
        Iface::ZxdgExporterV1 => route!(zxdg_exporter_v1),
        Iface::ZxdgImporterV1 => route!(zxdg_importer_v1),
        Iface::ZxdgExportedV1 => route!(zxdg_exported_v1),
        Iface::ZxdgImportedV1 => route!(zxdg_imported_v1),
        Iface::ZxdgExporterV2 => route!(zxdg_exporter_v2),
        Iface::ZxdgImporterV2 => route!(zxdg_importer_v2),
        Iface::ZxdgExportedV2 => route!(zxdg_exported_v2),
        Iface::ZxdgImportedV2 => route!(zxdg_imported_v2),
        Iface::WpCursorShapeManagerV1 => route!(wp_cursor_shape_manager_v1),
        Iface::WpCursorShapeDeviceV1 => route!(wp_cursor_shape_device_v1),
        Iface::ZwpPrimarySelectionDeviceManagerV1 => {
            route!(zwp_primary_selection_device_manager_v1)
        }
        Iface::ZwpPrimarySelectionDeviceV1 => route!(zwp_primary_selection_device_v1),
        Iface::ZwpPrimarySelectionSourceV1 => route!(zwp_primary_selection_source_v1),
        Iface::ZwpPrimarySelectionOfferV1 => route!(zwp_primary_selection_offer_v1),
        Iface::XdgActivationV1 => route!(xdg_activation_v1),
        Iface::XdgActivationTokenV1 => route!(xdg_activation_token_v1),
        Iface::ExtBackgroundEffectManagerV1 => route!(ext_background_effect_manager_v1),
        Iface::ExtBackgroundEffectSurfaceV1 => route!(ext_background_effect_surface_v1),
        Iface::WpViewporter => route!(wp_viewporter),
        Iface::WpViewport => route!(wp_viewport),
        Iface::WpFractionalScaleManagerV1 => route!(wp_fractional_scale_manager_v1),
        Iface::WpFractionalScaleV1 => route!(wp_fractional_scale_v1),
        Iface::WpPresentation => route!(wp_presentation),
        Iface::WlDataDeviceManager => route!(wl_data_device_manager),
        Iface::WlDataDevice => route!(wl_data_device),
        Iface::WlDataSource => route!(wl_data_source),
        Iface::WlDataOffer => route!(wl_data_offer),
        Iface::WlPointer => route!(wl_pointer),
        Iface::WlKeyboard => route!(wl_keyboard),
        Iface::WlOutput => route!(wl_output),
        Iface::ZwpLinuxDmabufV1 => route!(zwp_linux_dmabuf_v1),
        Iface::ZwpLinuxBufferParamsV1 => route!(zwp_linux_buffer_params_v1),
        Iface::ZwpLinuxDmabufFeedbackV1 => route!(zwp_linux_dmabuf_feedback_v1),
        Iface::WpFifoManagerV1 => route!(wp_fifo_manager_v1),
        Iface::WpFifoV1 => route!(wp_fifo_v1),
        Iface::WpCommitTimingManagerV1 => route!(wp_commit_timing_manager_v1),
        Iface::WpCommitTimerV1 => route!(wp_commit_timer_v1),
        Iface::WpTearingControlManagerV1 => route!(wp_tearing_control_manager_v1),
        Iface::WpTearingControlV1 => route!(wp_tearing_control_v1),
        Iface::WpLinuxDrmSyncobjManagerV1 => route!(wp_linux_drm_syncobj_manager_v1),
        Iface::WpLinuxDrmSyncobjTimelineV1 => route!(wp_linux_drm_syncobj_timeline_v1),
        Iface::WpLinuxDrmSyncobjSurfaceV1 => route!(wp_linux_drm_syncobj_surface_v1),
        _ => Err(Fault::implementation(id, "interface not implemented")),
    }
}
