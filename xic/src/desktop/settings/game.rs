//! Game mode's settings.

use super::{Change, Key, on_off, switch};
use crate::game::Tune;

pub(super) const KEYS: [Key; 4] = [MODE, NOTIFICATIONS, NIGHT_LIGHT, BUILDS];

const MODE: Key = Key {
    name: "game-mode",
    shape: "choice off on",
    takes: "on or off",
    read: |v| switch(v).map(Tune::On).map(Change::Game),
    show: |now| on_off(now.game.on),
};

const NOTIFICATIONS: Key = Key {
    name: "game-notifications",
    shape: "choice off on",
    takes: "on (kept quiet during a game) or off",
    read: |v| switch(v).map(Tune::Notifications).map(Change::Game),
    show: |now| on_off(now.game.notifications),
};

const NIGHT_LIGHT: Key = Key {
    name: "game-night-light",
    shape: "choice off on",
    takes: "on (off during a game) or off",
    read: |v| switch(v).map(Tune::NightLight).map(Change::Game),
    show: |now| on_off(now.game.night_light),
};

const BUILDS: Key = Key {
    name: "game-builds",
    shape: "choice off on",
    takes: "on (one build at a time during a game) or off",
    read: |v| switch(v).map(Tune::Builds).map(Change::Game),
    show: |now| on_off(now.game.builds),
};
