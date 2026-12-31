//! What the widgets of the window share.

use qxtui::core::canvas::{Canvas, Part, PartState, Sign};
use qxtui::core::theme::Theme;
use qxtui::render::TextStyle;
use qxtui::{Color, Rect};

pub fn ink(fg: Color, bg: Color) -> TextStyle {
    TextStyle { fg, bg, bold: false }
}

/// `sign` in the middle of `area`, whose other cells are blank, or `letter` there where a terminal
/// can't draw it.
pub fn sign(canvas: &mut Canvas<'_>, area: Rect, (sign, letter): (Sign, &str), style: TextStyle) {
    let mark = Part::Mark { sign, ink: style.fg, ground: style.bg };
    canvas.part(mark, area, PartState::default());
    canvas.text(area.x + area.w / 2, area.y, letter, style);
}

/// How much is left of what is cut or being dragged, where it lies.
pub const PALE: f32 = 0.3;

/// The panel's ground to mix colours with. Its own is often the terminal's, which has none.
pub fn solid(theme: &Theme) -> Color {
    match theme.panel_bg.is_rgb() {
        true => theme.panel_bg,
        false => theme.overlay_ground(),
    }
}

/// `colour` as it is when pale, on `ground`.
pub fn paler(theme: &Theme, ground: Color, colour: Color) -> Color {
    let ground = if ground.is_rgb() { ground } else { theme.overlay_ground() };
    ground.mix(colour, PALE)
}

/// The ink of its name and the ground of the folder a drop would go into, in every view.
pub fn target_colors(theme: &Theme) -> (Color, Color) {
    (theme.title, solid(theme).mix(theme.accent, 0.16))
}

/// A row's colours in the half not in use: the choice shows, and calmly.
pub fn calm_colors(canvas: &Canvas<'_>) -> (Color, Color) {
    let theme = canvas.theme();
    (theme.text, solid(theme).mix(theme.dim, 0.16))
}

/// The ink and ground of a row. Without shapes the theme marks a row by its ink alone, which is
/// too little to find the selection by: there the ground is tinted as well.
pub fn row_colors(canvas: &Canvas<'_>, lit: bool) -> (Color, Color) {
    let theme = canvas.theme();
    let colors = canvas.row_colors(lit, theme.text);
    let mut ground = colors.bg;
    if !canvas.has_shapes() && ground == theme.panel_bg {
        ground = solid(theme).mix(theme.accent, if lit { 0.2 } else { 0.09 });
    }
    (colors.fg, ground)
}
