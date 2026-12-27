//! What windows are: tiles of the strip or floats as they open.

use super::{Change, Key};

pub(super) const KEYS: [Key; 1] = [Key {
    name: "new-windows",
    shape: "choice tile float",
    takes: "tile or float: what a window opens as that no rule says it of",
    read: |v| match v {
        "tile" => Some(Change::NewWindowsFloat(false)),
        "float" => Some(Change::NewWindowsFloat(true)),
        _ => None,
    },
    show: |now| if now.floats { "float" } else { "tile" }.into(),
}];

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
    fn rejects_anything_else() {
        for value in ["", "on", "Float", "floating"] {
            assert!(read("new-windows", value).is_err(), "{value:?}");
        }
    }
}
