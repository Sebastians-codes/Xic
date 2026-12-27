//! What windows are: tiles of the strip or floats as they open, and whether
//! they have titlebars.

use crate::desktop::opens;

use super::{COLOUR, Change, Key, colour, on_off, switch};

pub(super) const KEYS: [Key; 4] = [
    Key {
        name: "new-windows",
        shape: "choice tile float",
        takes: "tile or float: what a window opens as that no rule says it of",
        read: |v| match v {
            "tile" => Some(Change::NewWindowsFloat(false)),
            "float" => Some(Change::NewWindowsFloat(true)),
            _ => None,
        },
        show: |now| if now.floats.0 { "float" } else { "tile" }.into(),
    },
    Key {
        name: "workspace-windows",
        shape: "text",
        takes: "auto, or NAME@tile or NAME@float of single workspaces, parted by ;",
        read: |v| opens::read_own(v).map(Change::WorkspacesFloat),
        show: |now| opens::show_own(now.floats.1),
    },
    Key {
        name: "titlebars",
        shape: "choice off on",
        takes: "on or off",
        read: |v| switch(v).map(Change::Titlebars),
        show: |now| on_off(now.titlebars),
    },
    Key {
        name: "titlebar-colour",
        shape: "colour",
        takes: COLOUR,
        read: |v| colour(v).map(Change::TitlebarColour),
        show: |now| format!("{:06x}", now.look.titlebar),
    },
];

#[cfg(test)]
mod tests {
    use super::super::read;
    use super::*;

    #[test]
    fn accepts_tile_and_float() {
        let float = |on| Ok(Change::NewWindowsFloat(on));
        assert_eq!(read("new-windows", "tile"), float(false));
        assert_eq!(read("new-windows", "float"), float(true));
    }

    #[test]
    fn titlebars_are_on_or_off_and_of_a_colour() {
        assert_eq!(read("titlebars", "on"), Ok(Change::Titlebars(true)));
        assert_eq!(read("titlebars", "off"), Ok(Change::Titlebars(false)));
        let colour = Ok(Change::TitlebarColour(0x1c1c24));
        assert_eq!(read("titlebar-colour", "1c1c24"), colour);
        for (name, value) in [("titlebars", "32"), ("titlebar-colour", "dark")] {
            assert!(read(name, value).is_err(), "{name} {value}");
        }
    }

    #[test]
    fn rejects_anything_else() {
        for value in ["", "on", "Float", "floating"] {
            assert!(read("new-windows", value).is_err(), "{value:?}");
        }
    }
}
