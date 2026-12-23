#!/usr/bin/env bash
# Frame pacing of a game in xic on this virtual terminal, measured as
# frames.sh does nested, but on the real display, where xic can scan the game
# out directly. Through tty-run.sh: log in on a spare terminal (Ctrl+Alt+F3)
# and run it there. gamescope runs vkcube fullscreen at the monitor's size and
# four stretches are measured: direct scanout and composed (as Mod+Shift+D
# switches, here through `xic set direct-scanout`), each with the machine
# idle and with every core busy at the lowest priority. Then xic ends by
# itself and the report is printed and kept beside the log. Takes about
# XIC_FRAMES_SECONDS * 4 + 20 seconds (80 s by default); Ctrl+Alt+Backspace
# ends it early, and tty-run.sh's watchdog ends a stuck one.
# After each stretch the NVIDIA GPU's power state and clocks are noted and
# printed with the report: composing waits longer for a GPU that has clocked
# down.
#   XIC_FRAMES_SECONDS=N   each stretch, default 15
#   XIC_TTY_LOG=FILE       as tty-run.sh; the phases, each process's niceness
#                          and class, and the report go beside it as
#                          FILE.phases, FILE.sched and FILE.report
# Needs gamescope and vkcube. Afterwards, the report again:
#   frames.sh --report FILE FILE.phases
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
for tool in gamescope vkcube; do
    command -v "$tool" >/dev/null || { echo "frames-tty: $tool is not installed" >&2; exit 2; }
done
seconds=${XIC_FRAMES_SECONDS:-15}
[[ $seconds =~ ^[0-9]+$ && $seconds -gt 0 ]] || {
    echo "frames-tty: XIC_FRAMES_SECONDS=$seconds is no whole number of seconds above 0" >&2
    exit 2
}
# The xic that runs, which tty-run.sh builds there unless it is named, and
# which the client asks to switch direct scanout.
binary=${XIC_TTY_BINARY:-}
if [[ -z $binary ]]; then
    source "$here/lib.sh"
    binary=$(cd "$here/.." && target_dir)/release/xic
fi
log=${XIC_TTY_LOG:-${XDG_CACHE_HOME:-$HOME/.cache}/xic/frames-tty-$(date +%Y%m%d-%H%M%S).log}
mkdir -p "$(dirname "$log")"
# Whatever an earlier run left here is no report of this one.
rm -f "$log" "$log.report"
: >"$log.phases"
: >"$log.sched"
: >"$log.clocks"

# Run by tty-run.sh inside xic's session once it listens.
cat >"$log.client" <<'CLIENT'
set -u
log=$1 seconds=$2 xic=$3
now() { python3 -I -c 'import time; print(time.monotonic_ns() // 1000)'; }
say() { echo "frames-tty: $*" >>"$log"; }
phase() {
    local begun
    begun=$(now)
    sleep "$seconds"
    echo "$1 $begun $(now)" >>"$log.phases"
    # Asked after the stretch, so that asking is not in its frames.
    command -v nvidia-smi >/dev/null && echo "$1: $(nvidia-smi \
        --query-gpu=pstate,clocks.gr,clocks.mem,utilization.gpu \
        --format=csv,noheader 2>&1)" >>"$log.clocks"
    say "measured $1"
    # Niceness and class as they ended up: ananicy renices by name.
    { echo "== $1"; ps -e -o pid,ni,cls,rtprio,comm |
        grep -E ' (xic|gamescope.*|vkcube|sh|PID)$' | grep -v ' ps$'; } >>"$log.sched"
}
load=()
loaded() {
    if [ "$1" = on ]; then
        for _ in $(seq "$(nproc)"); do
            # SCHED_IDLE too: a niceness alone may not survive ananicy.
            chrt --idle 0 nice -n 19 sh -c 'while :; do :; done' &
            load+=($!)
        done
    else
        kill "${load[@]}" 2>/dev/null
        load=()
    fi
}
# The first monitor's mode, where the focus starts: "monitor 0 on eDP-2: ...
# at 2560x1600@165.040", or "showing on eDP-2 at ..." from an older xic.
size=$(sed -n -E 's/.*(showing|monitor [0-9]+) on .* at ([0-9]+)x([0-9]+)@.*/\2 \3/p' "$log" | head -n 1)
set -- $size
w=${1:-1920} h=${2:-1080}
say "gamescope at ${w}x${h}"
# vkcube's window is square unless told: gamescope would show it smaller,
# centred over black, and no buffer would be the whole picture.
gamescope -f -W "$w" -H "$h" -w "$w" -h "$h" -- \
    vkcube --wsi xcb --width "$w" --height "$h" >>"$log" 2>&1 &
game=$!
sleep 6
"$xic" set direct-scanout on >>"$log" 2>&1
phase direct-idle
"$xic" set direct-scanout off >>"$log" 2>&1
sleep 1
phase composed-idle
loaded on
sleep 1
phase composed-loaded
"$xic" set direct-scanout on >>"$log" 2>&1
sleep 1
phase direct-loaded
loaded off
kill "$game" 2>/dev/null
sleep 1
say "done; ending xic"
kill -TERM "$(cat "$log.pid")"
CLIENT

status=0
XIC_DEBUG=frames XIC_TTY_LOG=$log XIC_TTY_TIMEOUT=$((seconds * 4 + 60)) \
    XIC_TTY_CLIENT="exec bash '$log.client' '$log' $seconds '$binary'" \
    "$here/tty-run.sh" || status=$?
rm -f "$log.client"
# tty-run.sh refused (no virtual terminal, a wrong time) before xic ran:
# nothing to report on.
if [[ ! -s $log ]]; then
    rm -f "$log" "$log.phases" "$log.sched" "$log.clocks"
    exit "$status"
fi
python3 -I "$here/frames_report.py" "$log" "$log.phases" | tee "$log.report"
if [[ -s $log.clocks ]]; then
    { echo "== GPU after each stretch: state, core, memory, busy"
        cat "$log.clocks"; } | tee -a "$log.report"
fi
echo "frames-tty: the report is $log.report"
exit "$status"
