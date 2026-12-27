#!/usr/bin/env bash
# Windows as they are handled by the mouse: the xiq of these sources under this
# xic, nested in a headless KWin as e2e.sh has it. Gives windows titlebars,
# drags them by those, to the monitor's edges too, minimizes, maximizes and
# closes them, resizes them by their borders, has new ones float, places those
# with the arrows, tiles them again, stacks them, and has tiles float where they
# are. Nothing appears on the current desktop.
# Takes about half a minute after the build.
#   windows.sh
# Needs e2e.sh's tools. Screenshots and logs stay in $XIC_E2E_DIR (default
# ~/.cache/xic/windows).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
(cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=windows.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/windows} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-90} exec scripts/e2e.sh "$@"
