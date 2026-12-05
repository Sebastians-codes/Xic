#!/usr/bin/env bash
# Compiles the keymap xic serves on hardware (SPEC.md: us and se, caps:escape)
# with the system's xkbcommon, once, at development time: xic itself has no
# xkb compiler. Run it after changing the layouts, then run the keymap tests
# (`cargo test --lib input::keymap`), which check xic's table of modifier
# keys against it.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
xkbcli compile-keymap --rules evdev --model pc105 --layout us,se --options caps:escape \
    >keymaps/us-se.xkb
