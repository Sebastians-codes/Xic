#!/usr/bin/env bash
# Input-to-picture latency on the machine's own display and mouse: xic on
# this virtual terminal through tty-run.sh, traced with XIC_DEBUG=latency,
# and a fullscreen window that answers each motion with a picture
# (xic-bench --latency). For about a minute, flick the mouse a few cm and
# stop for half a second, again and again: each flick's start follows one
# motion from the kernel's time of it to the flip that shows it, and each
# flick is a burst at the mouse's own polling rate (8 kHz on a gaming mouse).
# Phases of 12 s: idle, every core loaded at SCHED_IDLE, contended at xic's
# own nice, and the pointer locked (raw motion) idle and loaded. xic ends by
# itself after the last; the report is printed and kept. Log in on a spare
# terminal (Ctrl+Alt+F3) and run it there.
#   latency-tty.sh
#   XIC_LATENCY_PHASE=SECONDS  each phase's length (default 12)
# Off a virtual terminal it says so at once, before building anything. When
# tty-run.sh refuses to start xic, it ends with that status and no report.
# Notes are taken in memory ($XDG_RUNTIME_DIR) while it runs, since a write
# to the disk can hold xic up, and kept in ~/.cache/xic/latency-tty/TIME.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# As tty-run.sh checks it (XIC_TTY_NAME stands for `tty` in tests), before a
# build and a wait for Enter that would come to nothing.
name=${XIC_TTY_NAME:-$(tty || true)}
[[ $name == /dev/tty[0-9]* ]] || {
    echo "latency-tty: this is $name; log in on a virtual terminal (Ctrl+Alt+F3) and run it there" >&2
    exit 1
}
source "$here/lib.sh"
(cd "$here/.." && cargo build --release --bin xic --bin xic-bench)
target=$(cd "$here/.." && target_dir)/release
keep=${XDG_CACHE_HOME:-$HOME/.cache}/xic/latency-tty/$(date +%Y%m%d-%H%M%S)
notes=$(mktemp -d "${XDG_RUNTIME_DIR:?}/xic-latency.XXXXXX")
trap 'rm -rf "$notes"' EXIT
phase=${XIC_LATENCY_PHASE:-12}

cat <<EOF
xic will cover the screen with a dark window for about $((5 * (phase + 1) + 3)) s.
All along: flick the mouse a few cm, stop for half a second, flick again.
The pointer is locked for the last two phases; keep flicking.
xic ends by itself (Ctrl+Alt+Backspace ends it sooner). Press Enter to start.
EOF
read -r _ || true

status=0
XIC_DEBUG=latency XIC_TTY_LOG="$notes/xic-vulkan.log" \
    XIC_TTY_TIMEOUT=$((5 * (phase + 1) + 60)) XIC_TTY_BINARY="$target/xic" \
    XIC_TTY_CLIENT="exec python3 -I '$here/latency_tty.py' '$target/xic-bench' '$notes' '$notes/xic-vulkan.log.pid'" \
    "$here/tty-run.sh" || status=$?
if [[ ! -s $notes/xic-vulkan.log ]]; then
    echo "latency-tty: tty-run.sh did not start xic (status $status); no report" >&2
    exit $((status == 0 ? 1 : status))
fi
mkdir -p "$keep"
cp -p "$notes"/* "$keep"/ 2>/dev/null || true
python3 -I "$here/latency_report.py" "$keep" "$keep/xic-vulkan.log" | tee "$keep/report.txt"
echo "latency-tty: notes and report in $keep"
exit "$status"
