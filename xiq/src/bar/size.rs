//! How large a bar is, as the user chose it (Settings → Bar), per monitor.

/// Its width in percent of the usual, its height in pixels, and how large its
/// icons and texts are, in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u8,
    pub height: u8,
    pub zoom: u8,
}

/// The widths offered for the notch, and for the floating bar (of the
/// screen's). A full bar has the screen's.
pub const NOTCH_WIDTHS: [u8; 4] = [80, 100, 120, 140];
pub const FLOAT_WIDTHS: [u8; 4] = [40, 60, 80, 100];
/// (The droplets, 32 high, ride up into the lowest too.)
pub const HEIGHTS: [u8; 4] = [36, 44, 52, 60];
pub const ZOOMS: [u8; 4] = [85, 100, 120, 140];

impl Default for Size {
    fn default() -> Self {
        Self { width: 100, height: crate::config::BAR_H as u8, zoom: 100 }
    }
}

impl Size {
    pub fn h(self) -> u32 {
        self.height as u32
    }

    /// Of a length that is 1 at the usual size.
    pub fn scaled(self, v: f32) -> f32 {
        v * self.zoom as f32 / 100.0
    }

    pub fn px(self, v: u32) -> u32 {
        self.scaled(v as f32).round() as u32
    }

    /// What a file says, within what is offered.
    pub fn read(kept: &serde_json::Value) -> Self {
        let of = |key: &str, all: [u8; 4], usual: u8| kept[key].as_u64().map_or(usual, |v| v.clamp(all[0] as u64, all[3] as u64) as u8);
        let usual = Self::default();
        let widths = [FLOAT_WIDTHS[0], NOTCH_WIDTHS[0], FLOAT_WIDTHS[3], NOTCH_WIDTHS[3]];
        Self { width: of("width", widths, usual.width), height: of("height", HEIGHTS, usual.height), zoom: of("zoom", ZOOMS, usual.zoom) }
    }
}

impl Size {
    pub fn kept(self) -> serde_json::Value {
        serde_json::json!({"width": self.width, "height": self.height, "zoom": self.zoom})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_read_within_what_is_offered() {
        let read = |v| Size::read(&v);
        assert_eq!(read(serde_json::json!({})), Size::default());
        assert_eq!(Size::default(), Size { width: 100, height: 44, zoom: 100 });
        let kept = Size { width: 120, height: 36, zoom: 140 };
        assert_eq!(read(kept.kept()), kept);
        assert_eq!(read(serde_json::json!({"width": 9999, "height": 0, "zoom": -4})), Size { width: 140, height: 36, zoom: 100 });
        for (w, h) in NOTCH_WIDTHS.into_iter().chain(FLOAT_WIDTHS).zip(HEIGHTS.into_iter().cycle()) {
            assert_eq!(read(serde_json::json!({"width": w, "height": h})), Size { width: w, height: h, zoom: 100 });
        }
    }
}
