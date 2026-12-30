#!/usr/bin/env bash
# The launcher's shelf as it is used: the xiq of these sources under this xic,
# nested in a headless KWin as e2e.sh has it. Pins apps by key and from the
# menu while the launcher is open, searches with some pinned, and points at the
# power icons, which are never clicked. Nothing appears on the current desktop.
# Takes about half a minute after the build.
#   launcher.sh
# Needs e2e.sh's tools. Screenshots and logs stay in $XIC_E2E_DIR (default
# ~/.cache/xic/launcher).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[[ -n ${XLIP_XIQ:-} ]] || (cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=launcher.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/launcher} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-90} exec scripts/e2e.sh "$@"
