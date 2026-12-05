#!/usr/bin/env bash
# Runs xic on this virtual terminal, showing on the machine's display, with its
# log in a file, and gives the terminal back however xic ends. Log in on a
# spare terminal (Ctrl+Alt+F3) and run it there.
# While xic reads no input of its own it opens the card itself and leaves the
# keyboard to the console: Ctrl+Alt+Fn switches terminals, Ctrl+C ends xic.
#   XIC_TTY_LOG=FILE     default ~/.cache/xic/tty-TIME.log
#   XIC_TTY_CLIENT=CMD   run by sh once xic listens (default: foot with a
#                        running clock); empty: nothing
#   XIC_TTY_LOGIND=1     take the card from logind instead; no key works then
#                        until xic reads the keyboard itself
#   XIC_PANIC_TEST=1     xic panics after 5 s, to prove the terminal comes back
#   XIC_TTY_BINARY=PATH  run this xic instead of building one
# For tests: XIC_TTY_NAME stands for what `tty` says.
set -euo pipefail

name=${XIC_TTY_NAME:-$(tty || true)}
[[ $name == /dev/tty[0-9]* ]] || {
    echo "tty-run.sh: this is $name; log in on a virtual terminal (Ctrl+Alt+F3) and run it there" >&2
    exit 1
}
binary=${XIC_TTY_BINARY:-}
if [[ -z $binary ]]; then
    cd "$(dirname "${BASH_SOURCE[0]}")/.."
    source scripts/lib.sh
    cargo build --release --bin xic
    binary=$(target_dir)/release/xic
fi
log=${XIC_TTY_LOG:-${XDG_CACHE_HOME:-$HOME/.cache}/xic/tty-$(date +%Y%m%d-%H%M%S).log}
mkdir -p "$(dirname "$log")"
: >"$log"
clock='while :; do date +%T.%N; sleep 0.05; done'
client=${XIC_TTY_CLIENT-"exec foot sh -c '$clock'"}

saved=$(stty -g 2>/dev/null || true)
waiter=
restore() {
    [[ -z $waiter ]] || kill "$waiter" 2>/dev/null || true
    # Does nothing where xic gave the terminal back itself.
    "$binary" vt-restore >>"$log" 2>&1 || true
    if [[ -n $saved ]]; then
        # What was typed while the console did not show it.
        stty "$saved" || true
        while read -r -t 0.1 -n 1000 _; do :; done
    fi
    echo "tty-run.sh: the log is $log"
}
trap restore EXIT

if [[ -n $client ]]; then
    (
        for _ in $(seq 100); do
            socket=$(sed -n 's/.*clients can connect with WAYLAND_DISPLAY=\([^ ]*\).*/\1/p' "$log" | head -n 1)
            if [[ -n $socket ]]; then
                exec env -u DISPLAY WAYLAND_DISPLAY="$socket" sh -c "$client" >>"$log" 2>&1
            fi
            sleep 0.1
        done
        echo "tty-run.sh: xic opened no socket; no client started" >>"$log"
    ) </dev/null &
    waiter=$!
fi

direct=(XIC_TTY_DIRECT=1)
[[ -z ${XIC_TTY_LOGIND:-} ]] || direct=()
status=0
env -u WAYLAND_DISPLAY -u DISPLAY RUST_BACKTRACE=1 "${direct[@]}" \
    "$binary" --backend tty >>"$log" 2>&1 || status=$?
echo "tty-run.sh: xic ended with status $status"
exit "$status"
