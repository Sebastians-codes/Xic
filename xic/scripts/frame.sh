#!/usr/bin/env bash
# How a bar and a dock look together: the xiq of these sources under this xic,
# nested in a headless KWin as e2e.sh has it, with a dock at the bar's ends and
# at its own edge, and with the bar at every edge. No line, end or shadow may lie
# between the two where they are one piece. Nothing appears on the current desktop. Takes under a minute
# after the build.
#   frame.sh [part]
# The parts are frame.py's, side by side unless one is named.
# Needs e2e.sh's tools. Screenshots and logs stay in $XIC_E2E_DIR/<part>
# (default ~/.cache/xic/frame/<part>).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# (XLIP_XIQ names another build of xiq, such as the one just tested.)
[[ -n ${XLIP_XIQ:-} ]] || (cd ../xiq && cargo build --release --locked)
keep=${XIC_E2E_DIR:-$HOME/.cache/xic/frame}
part() {
    XLIP_PARTS=$1 XIC_E2E_DRIVER=frame.py XIC_E2E_DIR=$keep/$1 \
        XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-90} scripts/e2e.sh
}
if [[ $# -gt 0 ]]; then
    part "$1"
    exit
fi
runs=()
for one in corner under sides panels past menus moves hides; do
    part "$one" &
    runs+=($!)
done
failed=0
for run in "${runs[@]}"; do
    wait "$run" || failed=1
done
exit "$failed"
