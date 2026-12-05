#!/usr/bin/env bash
# Frame pacing of games in nested xic, measured: vkcube made fullscreen and
# gamescope running vkcube, each for a while with the machine idle and a while
# with every core busy at the lowest priority. xic traces each commit, picture
# and refresh (XIC_DEBUG=frames) and frames_report.py turns that into frame
# times, missed refreshes, stalls and latency. Nested, xic always composes; its
# direct scanout is the tty's (frames-tty.sh). xic runs in a headless KWin of
# its own as e2e.sh has it: nothing appears on the current desktop. Takes
# about two minutes, half of it with every core busy.
#   frames.sh [vkcube] [gamescope]   which games (default both)
#   XIC_FRAMES_SECONDS=N             each stretch measured, default 15
#   XIC_FRAMES_DEBUG=protocol        more for XIC_DEBUG to trace
# Where xic hears no commit for a second, stalls.txt notes what each thread
# of the game and of xic waits on.
#   frames.sh --report LOG [PHASES]  only the report of a trace
# Needs e2e.sh's tools, gamescope and vkcube. The log, phases.txt and
# report.txt stay in $XIC_E2E_DIR (default ~/.cache/xic/frames).
set -euo pipefail
here=$(dirname "${BASH_SOURCE[0]}")
if [[ ${1:-} == --report ]]; then
    shift
    exec python3 -I "$here/frames_report.py" "$@"
fi
for tool in gamescope vkcube; do
    command -v "$tool" >/dev/null || { echo "frames: $tool is not installed" >&2; exit 2; }
done
XIC_E2E_DRIVER=frames.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/frames} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-400} exec "$here/e2e.sh" "$@"
