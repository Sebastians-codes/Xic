# Keymaps

`us-se.xkb` is the keymap xic gives clients when it runs on hardware: the
layouts `us` and `se` as two groups, with `caps:escape` (SPEC.md). It is the
output of `scripts/keymap.sh` (`xkbcli compile-keymap`, libxkbcommon 1.13.2,
xkeyboard-config's data, MIT), kept as it came out. xic embeds it and works out
modifiers and the group itself (`src/input/keyboard.rs`); the keymap tests
check that against this file. Other layouts, chosen in the settings, are
compiled when they are, by the same `xkbcli` (`src/event_loop/keymap.rs`).
