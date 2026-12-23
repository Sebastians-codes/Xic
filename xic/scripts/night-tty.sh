#!/usr/bin/env bash
# The night light on this machine's displays: does the colour hardware take
# it? Log in on a spare terminal (Ctrl+Alt+F3), run it there and look: a white
# picture glides to warm, stays, glides back, turns warm again, and xic ends
# while it is warm, after which the console must be neutral. Then what the log
# says of it is printed. About 25 s; Ctrl+Alt+Backspace ends it sooner.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
command -v foot >/dev/null || { echo "night-tty: foot is not installed" >&2; exit 2; }
source "$here/lib.sh"
binary=${XIC_TTY_BINARY:-}
if [[ -z $binary ]]; then
    (cd "$here/.." && cargo build --release --bin xic)
    binary=$(cd "$here/.." && target_dir)/release/xic
fi
log=${XDG_CACHE_HOME:-$HOME/.cache}/xic/night-tty-$(date +%Y%m%d-%H%M%S).log
mkdir -p "$(dirname "$log")"
cat >"$log.client" <<'CLIENT'
log=$1 xic=$2
foot -o colors-dark.background=ffffff -o colors-dark.foreground=000000 \
    sh -c 'echo "The night light: white, then warm, then white, then warm."; sleep 60' &
sleep 3
say() {
    echo "night-tty: $*"
    "$xic" set "$@"
}
say night-temperature 3000
say night-light on
sleep 7
say night-light off
sleep 6
say night-light on
sleep 5
kill -TERM "$(cat "$log.pid")"
CLIENT
status=0
XIC_TTY_BINARY=$binary XIC_TTY_LOG=$log XIC_TTY_TIMEOUT=60 \
    XIC_TTY_CLIENT="exec sh '$log.client' '$log' '$binary'" "$here/tty-run.sh" || status=$?
rm -f "$log.client"
echo "night-tty: what xic said of it (nothing but the settings is good):"
grep -i "night" "$log" || true
exit "$status"
