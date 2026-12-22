#!/usr/bin/env bash
# A notification over a game on this machine's display: does the game stay
# scanned out, with the notification on the overlay plane, and what does it
# cost? Log in on a spare terminal (Ctrl+Alt+F3) and run it there; look at the
# top of the screen meanwhile. gamescope runs vkcube fullscreen for three
# stretches: alone, with notifications coming and going, and composed for
# comparison. Then xic ends by itself, and the frame report and what the log
# says of the plane are printed. About a minute; Ctrl+Alt+Backspace ends it.
#   XIC_FRAMES_SECONDS=N   each stretch, default 12
# Needs gamescope, vkcube, notify-send and dbus-run-session.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
for tool in gamescope vkcube notify-send dbus-run-session; do
    command -v "$tool" >/dev/null || { echo "overlay-tty: $tool is not installed" >&2; exit 2; }
done
# A bus of its own: the session's xiq has the notifications of the usual one.
[[ -n ${XIC_OVERLAY_BUS:-} ]] || XIC_OVERLAY_BUS=1 exec dbus-run-session -- "$0" "$@"
seconds=${XIC_FRAMES_SECONDS:-12}
[[ $seconds =~ ^[1-9][0-9]*$ ]] || { echo "overlay-tty: XIC_FRAMES_SECONDS=$seconds?" >&2; exit 2; }
source "$here/lib.sh"
binary=${XIC_TTY_BINARY:-$(cd "$here/.." && target_dir)/release/xic}
log=${XDG_CACHE_HOME:-$HOME/.cache}/xic/overlay-tty-$(date +%Y%m%d-%H%M%S).log
mkdir -p "$(dirname "$log")"
: >"$log.phases"
cat >"$log.client" <<'CLIENT'
log=$1 seconds=$2 xic=$3
now() { python3 -I -c 'import time; print(time.monotonic_ns() // 1000)'; }
phase() {
    begun=$(now)
    echo "overlay-tty: $1" >>"$log"
    sleep "$seconds"
    echo "$1 $begun $(now)" >>"$log.phases"
}
set -- $(sed -n -E 's/.*monitor [0-9]+ on .* at ([0-9]+)x([0-9]+)@.*/\1 \2/p' "$log" | head -n 1)
w=${1:-1920} h=${2:-1080}
gamescope -f -W "$w" -H "$h" -w "$w" -h "$h" -- \
    vkcube --wsi xcb --width "$w" --height "$h" >>"$log" 2>&1 &
game=$!
sleep 6
phase alone
(while :; do notify-send -t 2500 "Over the game" "This should be sharp, whole and not flicker."; sleep 3.5; done) >>"$log" 2>&1 &
notifying=$!
phase notified
kill "$notifying"
sleep 4
"$xic" set direct-scanout off >>"$log" 2>&1
phase composed
kill "$game"
sleep 1
kill -TERM "$(cat "$log.pid")"
CLIENT
status=0
XIC_DEBUG=frames XIC_TTY_LOG=$log XIC_TTY_TIMEOUT=$((seconds * 3 + 60)) \
    XIC_TTY_CLIENT="exec bash '$log.client' '$log' $seconds '$binary'" \
    "$here/tty-run.sh" || status=$?
rm -f "$log.client"
# tty-run.sh refused before xic ran: nothing to report on.
[[ -s $log ]] || { rm -f "$log" "$log.phases"; exit "$status"; }
python3 -I "$here/frames_report.py" "$log" "$log.phases" | tee "$log.report" || true
echo "== what the log says of planes and composing"
grep -aE '^overlay-tty:|composed:|scanned out$|plane was refused|small plane|a flip was refused' "$log" |
    sed -E 's/\(connector[^)]*\)//' | tee -a "$log.report"
echo "overlay-tty: the report is $log.report"
exit "$status"
