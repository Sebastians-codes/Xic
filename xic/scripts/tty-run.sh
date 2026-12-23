#!/usr/bin/env bash
# Runs xic on this virtual terminal, showing on the machine's display, with its
# log in a file, and gives the terminal back however xic ends. Log in on a
# spare terminal (Ctrl+Alt+F3) and run it there.
# logind gives xic the card and the input devices: xic reads the keyboard,
# Ctrl+Alt+Fn switches terminals and Ctrl+Alt+Backspace ends xic.
#   XIC_TTY_LOG=FILE     default ~/.cache/xic/tty-TIME.log
#   XIC_TTY_CLIENT=CMD   run by sh once xic listens (default: foot with a
#                        running clock); empty: nothing
#   XIC_TTY_DIRECT=1     open the card itself and leave the keyboard to the
#                        console instead (Ctrl+C ends xic): xic reads no input
#   XIC_TTY_TIMEOUT=N    a watchdog, 120 unless given, 0 for none: after N
#                        seconds xic is asked to end (SIGTERM), and killed
#                        XIC_TTY_GRACE (5) seconds later if it still runs.
#                        logind turns the console keyboard off, so a hung xic
#                        leaves no key to get out with: switch it off only once
#                        xic has proven itself
#   XIC_PANIC_TEST=1     xic panics after 5 s, to prove the terminal comes back
#   XIC_TTY_BINARY=PATH  run this xic instead of building one
# For tests: XIC_TTY_NAME stands for what `tty` says.
set -euo pipefail

name=${XIC_TTY_NAME:-$(tty || true)}
[[ $name == /dev/tty[0-9]* ]] || {
    echo "tty-run.sh: this is $name; log in on a virtual terminal (Ctrl+Alt+F3) and run it there" >&2
    exit 1
}
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
leave_live_session
timeout=${XIC_TTY_TIMEOUT:-120}
[[ $timeout != 0 ]] || timeout=
grace=${XIC_TTY_GRACE:-5}
for seconds in ${timeout:+"$timeout"} "$grace"; do
    [[ $seconds =~ ^[0-9]*\.?[0-9]+$ && ! $seconds =~ ^[0.]+$ ]] || {
        echo "tty-run.sh: $seconds is no number of seconds above 0" >&2
        exit 1
    }
done
binary=${XIC_TTY_BINARY:-}
if [[ -z $binary ]]; then
    cd "$(dirname "${BASH_SOURCE[0]}")/.."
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
watchdog=
# Where xic's process number goes, for the watchdog.
pidfile=${timeout:+$log.pid}
restore() {
    [[ -z $waiter ]] || kill "$waiter" 2>/dev/null || true
    [[ -z $watchdog ]] || kill "$watchdog" 2>/dev/null || true
    [[ -z $pidfile ]] || rm -f "$pidfile"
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

if [[ -n $timeout ]]; then
    echo "tty-run.sh: xic will be ended after $timeout s (XIC_TTY_TIMEOUT)" | tee -a "$log"
    rm -f "$pidfile"
    (
        napping=
        trap '[[ -z $napping ]] || kill "$napping" 2>/dev/null; exit 0' TERM
        nap() {
            sleep "$1" &
            napping=$!
            wait "$napping"
        }
        nap "$timeout"
        pid=$(cat "$pidfile")
        echo "tty-run.sh: $timeout s are up; asking xic to end"
        kill -TERM "$pid" || exit 0
        nap "$grace"
        echo "tty-run.sh: xic did not end; killing it"
        kill -KILL "$pid" || true
    ) </dev/null >>"$log" 2>&1 &
    watchdog=$!
fi

# xic stays in the foreground, where Ctrl+C reaches it; the shell in between
# only notes the process number, which xic then has.
status=0
env -u WAYLAND_DISPLAY -u DISPLAY RUST_BACKTRACE=1 \
    sh -c '[ -z "$0" ] || echo $$ >"$0"; exec "$@"' "$pidfile" \
    "$binary" --backend tty >>"$log" 2>&1 || status=$?
echo "tty-run.sh: xic ended with status $status"
exit "$status"
