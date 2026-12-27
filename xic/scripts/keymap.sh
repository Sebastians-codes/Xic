#!/usr/bin/env bash
# Compiles the keymap xic starts with on hardware (SPEC.md: us and se,
# caps:escape) with the system's xkbcommon, once, at development time: xic
# itself has no xkb compiler, and has this one embedded. After changing the
# layouts change `layouts::Chosen::default` too, then run the keymap tests
# (`cargo test --lib input::`), which check both against it.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
xkbcli compile-keymap --rules evdev --model pc105 --layout us,se --options caps:escape \
    >keymaps/us-se.xkb
