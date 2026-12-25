#!/usr/bin/env bash
# xlip as it is used: the xiq of these sources under this xic, nested in a
# headless KWin as e2e.sh has it, with clips made for the run. Opens it, plays
# a clip, makes one no larger than 10 MB and finds it on the clipboard, drags
# one onto a terminal, deletes one, lets a rule delete, has two in one that is
# cut, framed, written on and put under music, and records a stand-in for a
# game, a screen, an area and a window. Nothing appears on the current desktop
# and no clip of the user's is touched. Takes about three minutes after the
# build.
#   xlip.sh
# XLIP_PARTS names some of its parts; "odd" needs "game" before it, "rules" the
# star "edits" gives.
# XLIP_XIQ runs another build of xiq, such as an older one to compare.
# Needs e2e.sh's tools and ffmpeg. Screenshots and logs stay in $XIC_E2E_DIR
# (default ~/.cache/xic/xlip).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
(cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=xlip.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/xlip} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-300} exec scripts/e2e.sh "$@"
