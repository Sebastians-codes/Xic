#!/usr/bin/env bash
# The user's own shortcuts as they are made and used: the xiq of these sources
# under this xic, nested in a headless KWin as e2e.sh has it. On the page of
# all shortcuts Close gets another key, a command gets one that did something,
# both are pressed with a window in use, the shell is started again, and all is
# put back. Nothing appears on the current desktop. Takes about half a minute
# after the build.
#   shortcuts.sh
# Needs e2e.sh's tools. Screenshots and logs stay in $XIC_E2E_DIR (default
# ~/.cache/xic/shortcuts).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[[ -n ${XLIP_XIQ:-} ]] || (cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=shortcuts.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/shortcuts} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-90} exec scripts/e2e.sh "$@"
