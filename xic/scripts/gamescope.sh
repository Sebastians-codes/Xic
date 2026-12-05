#!/usr/bin/env bash
# The gaming check: gamescope running vkcube inside xic, nested in a headless
# KWin of its own as e2e.sh has it. gamescope must come up fullscreen with its
# picture on screen, lock the pointer, get every relative motion, give the
# lock up to a Mod bind and close by one. Nothing appears on the current
# desktop. Takes about half a minute.
#   gamescope.sh
# Needs e2e.sh's tools, gamescope and vkcube. Logs and screenshots stay in
# $XIC_E2E_DIR (default ~/.cache/xic/gamescope).
set -euo pipefail
for tool in gamescope vkcube; do
    command -v "$tool" >/dev/null || { echo "gamescope: $tool is not installed" >&2; exit 2; }
done
XIC_E2E_DRIVER=gamescope.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/gamescope} \
    exec "$(dirname "${BASH_SOURCE[0]}")/e2e.sh" "$@"
