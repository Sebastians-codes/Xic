#!/usr/bin/env bash
# The default applications as they are chosen and used: the xiq of these sources
# under this xic, nested in a headless KWin as e2e.sh has it, with stand-ins for
# the apps. On the settings' page another terminal and another file manager are
# chosen; then Mod+Return opens that terminal, and an app that needs one runs in
# it. Nothing appears on the current desktop. Takes about 15 seconds after the
# build.
#   defaults.sh
# Needs e2e.sh's tools. Screenshots and logs stay in $XIC_E2E_DIR (default
# ~/.cache/xic/defaults).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[[ -n ${XLIP_XIQ:-} ]] || (cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=defaults.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/defaults} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-60} exec scripts/e2e.sh "$@"
