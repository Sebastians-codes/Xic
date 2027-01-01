# Vendored protocol specs

These XML files are the Wayland protocol specs xic implements. They aren't
dependencies: `build.rs` reads them with our own parser and generates Rust.
Copied unchanged from the system's `wayland` and `wayland-protocols`
packages; their license headers must stay intact.

| File | Interfaces (version in file) | Source | Used for |
|---|---|---|---|
| wayland.xml | wl_* core (compositor 7, seat 11, output 4, ...) | /usr/share/wayland | everything |
| xdg-shell.xml | xdg_wm_base 7 | wayland-protocols stable | application windows |
| xdg-decoration-unstable-v1.xml | zxdg_decoration_manager_v1 2 | wayland-protocols unstable | server-side decorations (no CSD) |
| linux-dmabuf-v1.xml | zwp_linux_dmabuf_v1 6 | wayland-protocols stable | the host's GPU (nested); client dmabufs (M4) |
| commit-timing-v1.xml | wp_commit_timing_manager_v1 1 | wayland-protocols staging | frames shown no earlier than a time |
| tearing-control-v1.xml | wp_tearing_control_manager_v1 1 | wayland-protocols staging | whether a surface may tear (kept for M7) |
| fifo-v1.xml | wp_fifo_manager_v1 1 | wayland-protocols staging | frames queued one per refresh |
| linux-drm-syncobj-v1.xml | wp_linux_drm_syncobj_manager_v1 1 | wayland-protocols staging | clients' explicit synchronization |
| cursor-shape-v1.xml | wp_cursor_shape_manager_v1 2 | wayland-protocols staging | host cursor in nested mode; cursors for clients |
| primary-selection-unstable-v1.xml | zwp_primary_selection_device_manager_v1 1 | wayland-protocols unstable | middle-click paste, shared with the host |
| xdg-activation-v1.xml | xdg_activation_v1 1 | wayland-protocols staging | a program asking for focus |
| ext-background-effect-v1.xml | ext_background_effect_manager_v1 1 | wayland-protocols staging | blur behind the surfaces that ask |
| viewporter.xml | wp_viewporter 1 | wayland-protocols stable | cropping and scaling surfaces |
| single-pixel-buffer-v1.xml | wp_single_pixel_buffer_manager_v1 1 | wayland-protocols staging | a colour as a buffer, drawn without a texture |
| alpha-modifier-v1.xml | wp_alpha_modifier_v1 1 | wayland-protocols staging | surfaces shown fainter than their buffers |
| content-type-v1.xml | wp_content_type_manager_v1 1 | wayland-protocols staging | whether a surface shows a photo, a video or a game; kept only |
| xdg-foreign-unstable-v1.xml | zxdg_exporter_v1 1, zxdg_importer_v1 1 | wayland-protocols unstable | the same as v2, for GTK 3 |
| xdg-foreign-unstable-v2.xml | zxdg_exporter_v2 1, zxdg_importer_v2 1 | wayland-protocols unstable | an app's window as the parent of a portal's dialog |
| xdg-dialog-v1.xml | xdg_wm_dialog_v1 1 | wayland-protocols staging | windows that are dialogs, modal or not; kept only |
| fractional-scale-v1.xml | wp_fractional_scale_manager_v1 1 | wayland-protocols staging | telling clients the scale (1 today) |
| presentation-time.xml | wp_presentation 3 | wayland-protocols stable | when a frame was shown |
| pointer-constraints-unstable-v1.xml | zwp_pointer_constraints_v1 1 | wayland-protocols unstable | pointer lock and confinement, asked of the host too |
| relative-pointer-unstable-v1.xml | zwp_relative_pointer_manager_v1 1 | wayland-protocols unstable | motion without a position, for games |
| pointer-gestures-unstable-v1.xml | zwp_pointer_gestures_v1 2 | wayland-protocols unstable | pinch and swipe for apps; no hold (version 3) |
| ext-session-lock-v1.xml | ext_session_lock_manager_v1 1 | wayland-protocols staging | the lock screen, for programs xic starts |
| ext-image-capture-source-v1.xml | ext_image_capture_source_v1 1, ext_output_image_capture_source_manager_v1 1 | wayland-protocols staging | what can be captured: monitors, and what `xic_picker_v1` gives |
| ext-image-copy-capture-v1.xml | ext_image_copy_capture_manager_v1 1 | wayland-protocols staging | screenshots and screen sharing, for the portal |
| ext-data-control-v1.xml | ext_data_control_manager_v1 1 | wayland-protocols staging | the clipboard without a window, for the screenshot binds |
| ext-idle-notify-v1.xml | ext_idle_notifier_v1 2 | wayland-protocols staging | hearing that the user does nothing |
| idle-inhibit-unstable-v1.xml | zwp_idle_inhibit_manager_v1 1 | wayland-protocols unstable | a surface in sight keeping the user from counting as idle |
| xdg-output-unstable-v1.xml | zxdg_output_manager_v1 3 | wayland-protocols unstable | where each monitor lies and its logical size |
| xic-shell-v1.xml | xic_shell_v1 17 | xic's own, written here | workspaces, windows and actions, for xic's shell |
| xic-picker-v1.xml | xic_picker_v1 1 | xic's own, written here | the user picking a screen or window to share, for the portal |
| xic-press-drag-v1.xml | xic_press_drag_v1 1 | xic's own, written here | a program inside a window dragging with the button held on it, as from a terminal |
| xic-copies-v1.xml | xic_copies_v1 1 | xic's own, written here | how much of what is copied is kept, and how long, for what keeps it |
| wlr-layer-shell-unstable-v1.xml | zwlr_layer_shell_v1 4 | wlr-protocols package | bars, wallpapers, launchers, for programs xic starts |
| wlr-output-management-unstable-v1.xml | zwlr_output_manager_v1 4 | wlr-protocols package | seeing and scaling the monitor, for programs xic starts |
| wlr-output-power-management-unstable-v1.xml | zwlr_output_power_manager_v1 1 | wlr-protocols package | switching displays off with nobody there, for programs xic starts |
| keyboard-shortcuts-inhibit-unstable-v1.xml | zwp_keyboard_shortcuts_inhibit_manager_v1 1 | wayland-protocols unstable | a client saying it takes shortcuts; xic keeps its Mod binds |

xic advertises its own (often lower) version per global; that version, not
the file's, is what clients get.
