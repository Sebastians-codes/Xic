#!/usr/bin/env bash
# Measures the running xic while a game is played: when each of its frames
# came and was shown (20 s), then how long the mouse's reports take through
# xic (10 s). Start it, then go back to the game: it waits until a fullscreen
# window has had the focus for 10 s (10 minutes at most). No sudo. Keep moving
# the mouse in the second part.
#   scripts/measure-game.sh NAME     NAME says what is tried: gamescope, direct
# Results go to ~/.cache/xic/measure/NAME-TIME; what was measured before is
# printed again with `cat ~/.cache/xic/measure/*/report`. The traces end by
# themselves, also when this script is stopped.
#   XIC_MEASURE_LOG=FILE  the running xic's log, else the newest session's
#   XIC_MEASURE_WAIT=N    the pause between looks for the game, default 2
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source "$here/lib.sh"
name=${1:-}
[[ $name =~ ^[A-Za-z0-9_-]+$ ]] || { echo "usage: measure-game.sh NAME" >&2; exit 2; }
xic=${XIC_BINARY:-$HOME/.local/bin/xic}
log=${XIC_MEASURE_LOG:-}
if [[ -z $log ]]; then
    logs=("$HOME"/.local/state/xic/session-*.log)
    log=${logs[-1]}
fi
[[ -f $log ]] || { echo "measure-game: no log of a running xic at $log" >&2; exit 1; }
in_game() { "$xic" dump | fullscreen_focused; }

"$xic" dump >/dev/null
echo "measure-game: go back to the game; waiting for it"
held=0
for _ in $(seq 300); do
    if in_game; then held=$((held + 1)); else held=0; fi
    ((held < 5)) || break
    sleep "${XIC_MEASURE_WAIT:-2}"
done
((held >= 5)) || { echo "measure-game: no game had the focus for long enough" >&2; exit 1; }
out=${XDG_CACHE_HOME:-$HOME/.cache}/xic/measure/$name-$(date +%Y%m%d-%H%M%S)
mkdir -p "$out"

# Traces $2 for $1 seconds, and keeps what the log got meanwhile in $3.
trace() {
    local from
    from=$(stat -c %s "$log")
    "$xic" trace "$1" "$2"
    sleep "$(($1 + 1))"
    tail -c "+$((from + 1))" "$log" >"$3"
}
trace 20 frames "$out/frames.log"
trace 10 latency "$out/input.log"
{
    echo "== $name, $(date '+%F %T'), $("$xic" --version)"
    in_game || echo "the game had lost the focus at the end: measure again"
    python3 "$here/frames_report.py" "$out/frames.log"
    python3 "$here/input_report.py" "$out/input.log"
} >"$out/report"
gzip -f "$out/frames.log" "$out/input.log"
cat "$out/report"
