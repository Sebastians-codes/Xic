#!/usr/bin/env bash
# The update rehearsed: the installed xic and xiq replaced by those of these
# sources, as `fedup sync` does it, and gone back from, in a home of its own
# with copies of the user's xic and xiq settings, nested in a headless KWin as
# e2e.sh has it. Runs the real login and install scripts; cargo, sudo and what
# would reach the desktop are stand-ins. Nothing installed is changed and
# nothing appears on the current desktop. Takes about a minute after the build.
#   rehearse.sh
#   XIC_OLD=DIR   the xic and xiq to replace, default ~/.local/bin
# Needs e2e.sh's tools. Not rehearsed: the terminal itself and xic covered
# from the start, which only a login has. Logs stay in $XIC_E2E_DIR
# (default ~/.cache/xic/rehearse).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
(cd ../xiq && cargo build --release --locked)
XIC_OLD=${XIC_OLD:-$HOME/.local/bin} XIC_SETTINGS=${XDG_STATE_HOME:-$HOME/.local/state}/xiq \
    XIC_PIPELINES=$HOME/.cache/xic XIC_E2E_DRIVER=rehearse.py \
    XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/rehearse} XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-240} \
    exec scripts/e2e.sh "$@"
