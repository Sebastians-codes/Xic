//! The colours of the viewer and of what floats on a picture, made from the theme's.

use desk::shade;
use qxtui::core::theme::Theme;
use qxtui::{Color, Size};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones {
    /// The ground pictures stand on in the viewer.
    pub stage: Color,
    /// The body of a bar.
    pub body: Color,
    pub text: Color,
    pub dim: Color,
    /// What is still to come of a line.
    pub track: Color,
    pub accent: Color,
    /// How much there is of something, or how far it has come.
    pub level: Color,
    /// On the accent.
    pub on_accent: Color,
}

/// What something written in cells stands on, and can be drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub tones: Tones,
    pub ground: Color,
    /// A cell's size where shapes and signs can be drawn.
    pub masks: Option<Size>,
}

impl Tones {
    pub fn of(theme: &Theme) -> Self {
        let black = Color::rgb(0, 0, 0);
        let over = match theme.overlay_ground().to_rgb() {
            ground if ground.is_default() => black.mix(theme.text.to_rgb(), 0.1),
            ground => ground,
        };
        let (text, accent) = (theme.text.to_rgb(), theme.accent.to_rgb());
        // a light theme's stage stays light: its text is dark on it
        let dark = over.luma() < text.luma();
        let deep = if dark { 0.35 } else { 0.06 };
        Self {
            stage: over.mix(black, deep),
            body: over.mix(text, 0.04),
            text,
            dim: theme.dim.to_rgb().mix(text, 0.25),
            track: over.mix(text, 0.2),
            accent,
            level: shade::level(theme).to_rgb(),
            on_accent: match () {
                () if accent.luma() < 120 => Color::rgb(255, 255, 255),
                () if dark => over.mix(black, 0.5),
                () => text,
            },
        }
    }

    /// The same as seen through: every colour gone over into the body's, but for `light` of it.
    pub fn at(self, light: f32) -> Self {
        let near = |color: Color| self.body.mix(color, light.clamp(0.0, 1.0));
        Self {
            text: near(self.text),
            dim: near(self.dim),
            track: near(self.track),
            accent: near(self.accent),
            level: near(self.level),
            on_accent: near(self.on_accent),
            ..self
        }
    }
}
