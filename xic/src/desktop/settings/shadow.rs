//! The settings of shadows, of the focus ring's colours and fade, and of the
//! accents that are only handed on.

use super::{
    COLOUR, Change, Key, MOST_FADE_MS, MOST_RADIUS, colour, on_off, opacity, switch, whole,
};
use crate::desktop::monitors::screens;

/// The farthest a shadow may hang below or above its window, in pixels.
const MOST_HANG: i32 = 64;

/// 0 to 1: a shadow may be turned off for some windows alone.
fn strength(value: &str) -> Option<f32> {
    value.parse().ok().filter(|s| (0.0..=1.0).contains(s))
}

fn hang(value: &str) -> Option<i32> {
    let found = value.parse().ok();
    found.filter(|n| (-MOST_HANG..=MOST_HANG).contains(n))
}

const STRENGTH: &str = "0 to 1";

/// The focus ring's colours, or one as RRGGBBAA.
fn own_ring(value: &str) -> Option<Option<u32>> {
    if value == "auto" {
        return Some(None);
    }
    let digits = value.strip_prefix('#').unwrap_or(value);
    let hex = digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_hexdigit());
    Some(Some(u32::from_str_radix(digits, 16).ok().filter(|_| hex)?))
}

fn fade_ms(value: &str) -> Option<u64> {
    value.parse().ok().filter(|&ms| ms <= MOST_FADE_MS)
}

pub(super) const KEYS: [Key; 14] = [
    Key {
        name: "focus-ring-end",
        shape: "colour",
        takes: COLOUR,
        read: |v| colour(v).map(Change::FocusRingEnd),
        show: |now| format!("{:06x}", now.look.focus_ring_end),
    },
    Key {
        name: "focus-ring-angle",
        shape: "number 0 360 15",
        takes: "degrees, 0 to 360",
        read: |v| whole(v, 360).map(Change::FocusRingAngle),
        show: |now| now.look.ring_angle.to_string(),
    },
    Key {
        name: "focus-ring-opacity",
        shape: "number 0.1 1 0.05",
        takes: "above 0 and at most 1",
        read: |v| opacity(v).map(Change::FocusRingOpacity),
        show: |now| now.look.ring_opacity.to_string(),
    },
    Key {
        name: "client-ring",
        shape: "text",
        takes: "auto (the focus ring's colours), or one colour as RRGGBBAA",
        read: |v| own_ring(v).map(Change::ClientRing),
        show: |now| match now.look.client_ring {
            Some(colour) => format!("{colour:08x}"),
            None => "auto".into(),
        },
    },
    Key {
        name: "ring-colours",
        shape: "text",
        takes: "auto (the focus ring's), or CONNECTOR@RRGGBB,RRGGBB of each monitor, parted by ;, with a third between the two that it passes half way",
        read: |v| screens::read_rings(v).map(Change::Rings),
        show: |now| screens::show_rings(now.fades.rings()),
    },
    Key {
        name: "accents",
        shape: "text",
        takes: "auto (none), or CONNECTOR@RRGGBB,RRGGBB,RRGGBB of each monitor, parted by ;",
        read: |v| screens::read_accents(v).map(Change::Accents),
        show: |now| screens::show_accents(&now.screens.accents),
    },
    Key {
        name: "focus-fade-ms",
        shape: "number 0 500 25",
        takes: "milliseconds the ring takes to move to another window, 0 to 2000",
        read: |v| fade_ms(v).map(Change::FocusFadeMs),
        show: |now| now.focus_fade.as_millis().to_string(),
    },
    Key {
        name: "colour-fade-ms",
        shape: "number 0 2000 50",
        takes: "milliseconds a change of the ring's and shadows' colours takes, 0 to 2000",
        read: |v| fade_ms(v).map(Change::ColourFadeMs),
        show: |now| now.colour_fade.as_millis().to_string(),
    },
    Key {
        name: "shadow",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::Shadow),
        show: |now| on_off(now.look.shadow.on),
    },
    Key {
        name: "shadow-radius",
        shape: "number 0 64 2",
        takes: "pixels, 0 to 128",
        read: |v| whole(v, MOST_RADIUS).map(Change::ShadowRadius),
        show: |now| now.look.shadow.radius.to_string(),
    },
    Key {
        name: "shadow-offset",
        shape: "number -16 32 1",
        takes: "pixels it hangs below its window, -64 to 64",
        read: |v| hang(v).map(Change::ShadowOffset),
        show: |now| now.look.shadow.offset.to_string(),
    },
    Key {
        name: "shadow-colour",
        shape: "colour",
        takes: COLOUR,
        read: |v| colour(v).map(Change::ShadowColour),
        show: |now| format!("{:06x}", now.look.shadow.colour),
    },
    Key {
        name: "shadow-strength",
        shape: "number 0 1 0.05",
        takes: STRENGTH,
        read: |v| strength(v).map(Change::ShadowStrength),
        show: |now| now.look.shadow.strength.to_string(),
    },
    Key {
        name: "shadow-inactive",
        shape: "number 0 1 0.05",
        takes: STRENGTH,
        read: |v| strength(v).map(Change::ShadowInactive),
        show: |now| now.look.shadow.inactive.to_string(),
    },
];
