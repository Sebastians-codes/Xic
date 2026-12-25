#!/usr/bin/env bash
# The soundboard as it is used: the xiq of these sources under this xic, nested
# in a headless KWin as e2e.sh has it, with a sound server of its own whose
# speakers and microphone are made up. Puts sounds on the board, gives them
# keys, and has programs that record the microphone hear them: when a key is
# pressed with another window in use, when one of them comes later, and when
# one is gone. One of the sounds is that of a clip as it was edited in xlip.
# Then sound alone is kept and recorded, with two programs on tracks of their
# own. Nothing is heard on the current desktop, by its speakers or its
# microphone. Takes about a minute after the build.
#   xsboard.sh
# Needs e2e.sh's tools, ffmpeg, pipewire and wireplumber. Screenshots, sounds
# and logs stay in $XIC_E2E_DIR (default ~/.cache/xic/xsboard).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
(cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=xsboard.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/xsboard} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-120} exec scripts/e2e.sh "$@"
