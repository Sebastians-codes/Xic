//! Random and damaged bytes into every generated parser and into a
//! connection: an error or a message, never a panic.

use std::collections::VecDeque;
use std::io::Write;
use std::os::unix::net::UnixStream;

use wire::codec::{Args, Error};
use wire::conn::{Conn, Fill};
use wire::proto::*;
use wire::trace::{Direction, Message};

/// xorshift: our own PRNG, seeded so a failure reproduces.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }

    /// A message body, mostly of small words so that lengths and ids are
    /// often plausible, sometimes cut off mid-word.
    fn body(&mut self) -> Vec<u8> {
        let mut body = Vec::new();
        for _ in 0..self.below(12) {
            let word = match self.below(4) {
                0 => 0,
                1 => self.below(24) as u32,
                2 => u32::MAX - self.below(8) as u32,
                _ => self.below(u64::from(u32::MAX)) as u32,
            };
            body.extend_from_slice(&word.to_ne_bytes());
        }
        if self.below(4) == 0 {
            body.truncate(body.len().saturating_sub(self.below(4) as usize));
        }
        body
    }
}

type Parse = fn(u16, &[u8]) -> Result<(), Error>;

macro_rules! parsers {
    ($($module:ident),+ $(,)?) => {
        [$( ($module::NAME, [
            (|opcode, body| {
                let mut fds = VecDeque::new();
                $module::Request::parse(opcode, &mut Args::new(body, &mut fds)).map(|_| ())
            }) as Parse,
            (|opcode, body| {
                let mut fds = VecDeque::new();
                $module::Event::parse(opcode, &mut Args::new(body, &mut fds)).map(|_| ())
            }) as Parse,
        ]) ),+]
    };
}

#[test]
fn random_bodies_never_panic_any_parser_or_trace() {
    let all = parsers!(
        zwp_linux_dmabuf_v1,
        zwp_linux_buffer_params_v1,
        zwp_linux_dmabuf_feedback_v1,
        wp_fifo_manager_v1,
        wp_fifo_v1,
        wp_commit_timing_manager_v1,
        wp_commit_timer_v1,
        wp_tearing_control_manager_v1,
        wp_tearing_control_v1,
        wp_linux_drm_syncobj_manager_v1,
        wp_linux_drm_syncobj_timeline_v1,
        wp_linux_drm_syncobj_surface_v1,
        wp_single_pixel_buffer_manager_v1,
        wp_alpha_modifier_v1,
        wp_alpha_modifier_surface_v1,
        wp_content_type_manager_v1,
        wp_content_type_v1,
        xdg_wm_dialog_v1,
        xdg_dialog_v1,
        zxdg_exporter_v1,
        zxdg_exporter_v2,
        zxdg_importer_v1,
        zxdg_importer_v2,
        zxdg_exported_v1,
        zxdg_exported_v2,
        zxdg_imported_v1,
        zxdg_imported_v2,
        wl_display,
        wl_registry,
        wl_callback,
        wl_compositor,
        wl_shm_pool,
        wl_shm,
        wl_buffer,
        wl_data_offer,
        wl_data_source,
        wl_data_device,
        wl_data_device_manager,
        wl_shell,
        wl_shell_surface,
        wl_surface,
        wl_seat,
        wl_pointer,
        wl_keyboard,
        wl_touch,
        wl_output,
        wl_region,
        wl_subcompositor,
        wl_subsurface,
        wl_fixes,
        wp_cursor_shape_manager_v1,
        wp_cursor_shape_device_v1,
        zxdg_decoration_manager_v1,
        zxdg_toplevel_decoration_v1,
        xdg_wm_base,
        xdg_positioner,
        xdg_surface,
        xdg_toplevel,
        xdg_popup,
        wp_fractional_scale_manager_v1,
        wp_fractional_scale_v1,
        wp_presentation,
        wp_presentation_feedback,
        zwp_primary_selection_device_manager_v1,
        zwp_primary_selection_device_v1,
        zwp_primary_selection_offer_v1,
        zwp_primary_selection_source_v1,
        wp_viewporter,
        wp_viewport,
        ext_background_effect_manager_v1,
        ext_background_effect_surface_v1,
        xdg_activation_v1,
        xdg_activation_token_v1,
        zwp_pointer_constraints_v1,
        zwp_locked_pointer_v1,
        zwp_confined_pointer_v1,
        zwp_relative_pointer_manager_v1,
        zwp_relative_pointer_v1,
        zwp_pointer_gestures_v1,
        zwp_pointer_gesture_swipe_v1,
        zwp_pointer_gesture_pinch_v1,
        zwp_pointer_gesture_hold_v1,
        zwp_keyboard_shortcuts_inhibit_manager_v1,
        zwp_keyboard_shortcuts_inhibitor_v1,
        ext_session_lock_manager_v1,
        ext_session_lock_v1,
        ext_session_lock_surface_v1,
        ext_idle_notifier_v1,
        ext_idle_notification_v1,
        zwp_idle_inhibit_manager_v1,
        zwp_idle_inhibitor_v1,
        xic_shell_v1,
        xic_picker_v1,
        xic_pick_v1,
        zwlr_layer_shell_v1,
        zwlr_layer_surface_v1,
        zwlr_output_manager_v1,
        zwlr_output_head_v1,
        zwlr_output_mode_v1,
        zwlr_output_configuration_v1,
        zwlr_output_configuration_head_v1,
        zwlr_output_power_manager_v1,
        zwlr_output_power_v1,
        zxdg_output_manager_v1,
        zxdg_output_v1,
        ext_image_capture_source_v1,
        ext_output_image_capture_source_manager_v1,
        ext_foreign_toplevel_image_capture_source_manager_v1,
        ext_image_copy_capture_manager_v1,
        ext_image_copy_capture_session_v1,
        ext_image_copy_capture_frame_v1,
        ext_image_copy_capture_cursor_session_v1,
        ext_data_control_manager_v1,
        ext_data_control_device_v1,
        ext_data_control_source_v1,
        ext_data_control_offer_v1,
        xic_press_drag_v1,
        xic_copies_v1,
    );
    assert_eq!(all.len(), Iface::ALL.len(), "list every interface above");
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let mut accepted = 0;
    let mut rejected = 0;
    for (name, parsers) in all {
        let iface = Iface::from_name(name).unwrap();
        let tables = [iface.requests(), iface.events()];
        let directions = [Direction::Request, Direction::Event];
        for side in 0..2 {
            for opcode in 0..=tables[side].len() as u16 {
                for _ in 0..40 {
                    let body = random.body();
                    match parsers[side](opcode, &body) {
                        Ok(()) => accepted += 1,
                        Err(_) => rejected += 1,
                    }
                    let line = Message {
                        direction: directions[side],
                        iface,
                        object: 1,
                        opcode,
                        body: &body,
                    };
                    assert!(!line.to_string().is_empty());
                }
            }
        }
    }
    assert!(accepted > 100 && rejected > 100, "{accepted} {rejected}");
}

#[test]
fn random_streams_never_panic_a_connection() {
    let mut random = Random(42);
    for _ in 0..300 {
        let (mut peer, socket) = UnixStream::pair().unwrap();
        let mut conn = Conn::new(socket, 4096).unwrap();
        let mut stream = Vec::new();
        for _ in 0..random.below(20) {
            let body = random.body();
            let size = match random.below(8) {
                0 => random.below(0x1_0000) as u32,
                _ => 8 + body.len() as u32,
            };
            stream.extend_from_slice(&1_u32.to_ne_bytes());
            stream.extend_from_slice(&(size << 16).to_ne_bytes());
            stream.extend_from_slice(&body);
        }
        peer.write_all(&stream).unwrap();
        drop(peer);
        'read: while conn.fill().is_ok_and(|fill| fill != Fill::Closed) {
            loop {
                match conn.next_message() {
                    Ok(Some(mut message)) => {
                        let _ = wl_surface::Request::parse(message.opcode, &mut message.args);
                    }
                    Ok(None) => break,
                    Err(_) => break 'read,
                }
            }
        }
    }
}
