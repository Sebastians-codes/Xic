#!/usr/bin/env bash
# The development loop: builds, runs xic nested in the current Wayland session
# with the standard test clients, and does it again when a source file changes.
# Ctrl+C ends it.
#   XIC_DEMO=N            demo windows (default 3)
#   XIC_DEV_CLIENTS="..." clients to open (default "foot alacritty")
#   XIC_NESTED_MOD        default alt
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
source scripts/lib.sh
leave_live_session

cargo build --bins
target=$(target_dir)
runtime=$(mktemp -d "${XDG_RUNTIME_DIR:?}/xic-dev.XXXXXX")
xic_pid=
clients=()

stop() {
    local pid
    for pid in "${clients[@]}" $xic_pid; do
        kill -- "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    done
    clients=()
    xic_pid=
}
trap 'stop; kill "${watcher_PID:-}" 2>/dev/null || true; rm -rf "$runtime"' EXIT
trap 'exit 130' INT TERM

start() {
    XIC_NESTED_MOD=${XIC_NESTED_MOD:-alt} start_xic "$target/debug/xic" "$runtime" \
        - --demo "${XIC_DEMO:-3}"
    local socket name
    if ! socket=$(xic_socket "$runtime"); then
        echo "dev.sh: xic opened no socket, so no clients are started" >&2
        return
    fi
    for name in ${XIC_DEV_CLIENTS-foot alacritty}; do
        command -v "$name" >/dev/null || continue
        client "$socket" "$name" >/dev/null 2>&1 &
        clients+=($!)
    done
}

# Started before the first run: what changes during a build is not missed.
coproc watcher { exec "$target/debug/xic-watch" .; }
start
while read -r -u "${watcher[0]}" _; do
    if cargo build --bins; then
        stop
        start
    else
        echo "dev.sh: the build failed; the last good xic keeps running" >&2
    fi
done
