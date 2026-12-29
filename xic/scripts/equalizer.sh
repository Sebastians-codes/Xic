#!/usr/bin/env bash
# The sound popup's equalizer as it is used: the xiq of these sources under
# this xic, nested in a headless KWin as e2e.sh has it, with a sound server of
# its own whose speakers are a file. Picks a curve, draws one by pulling at its
# bands, names it and turns it off, and measures each time what comes out of
# the speakers. Nothing is heard, or changed, on the current desktop. Takes
# under a minute after the build.
#   equalizer.sh
# Needs e2e.sh's tools, ffmpeg, pipewire, pipewire-pulse and wireplumber.
# Screenshots, sound and logs stay in $XIC_E2E_DIR (default
# ~/.cache/xic/equalizer).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
(cd ../xiq && cargo build --release --locked)
XIC_E2E_DRIVER=equalizer.py XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/equalizer} \
    XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-90} exec scripts/e2e.sh "$@"
