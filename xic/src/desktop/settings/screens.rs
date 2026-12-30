//! The settings of where the monitors lie and what belongs to which.

use super::{Change, Key, on_off, switch};
use crate::desktop::monitors::{modes, screens};

pub(super) const KEYS: [Key; 5] = [
    Key {
        name: "screens",
        shape: "text",
        takes: "auto, or NAME@X,Y*SCALE of each monitor, parted by ;",
        read: |v| screens::read_places(v).map(Change::Screens),
        show: |now| screens::show_places(&now.screens.places),
    },
    Key {
        name: "modes",
        shape: "text",
        takes: "auto, or NAME@WIDTHxHEIGHT:HZ of each monitor, parted by ;",
        read: |v| modes::read_modes(v).map(Change::Modes),
        show: |now| modes::show_modes(&now.screens.wishes),
    },
    Key {
        name: "primary",
        shape: "text",
        takes: "auto, or a monitor's connector or make, model and serial",
        read: |v| screens::read_primary(v).map(Change::Primary),
        show: |now| screens::show_primary(now.screens.primary.as_deref()),
    },
    Key {
        name: "workspaces",
        shape: "text",
        takes: "auto, or NAME@1,2,3 of each monitor, parted by ;",
        read: |v| screens::read_homes(v).map(Change::Workspaces),
        show: |now| screens::show_homes(&now.screens.homes),
    },
    Key {
        name: "free-workspaces",
        shape: "choice off on",
        takes: "on or off: whether an empty workspace opens on the monitor with the focus, whichever it belongs to",
        read: |v| switch(v).map(Change::FreeWorkspaces),
        show: |now| on_off(now.layout.free_workspaces),
    },
];
