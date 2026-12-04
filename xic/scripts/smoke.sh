#!/usr/bin/env bash
# The real-client smoke list: runs xic nested, one run per client, and says
# which clients connected to it and which got a window mapped. Windows open in
# the current Wayland session.
#   smoke.sh [NAME...]     only these (see `apps` below)
#   smoke.sh --classify LOG  the verdict for one protocol trace
#   XIC_SMOKE_SECONDS      how long each client gets (default 8)
set -euo pipefail

# What a trace of xic with one client shows it reached.
classify() {
    awk '
        / protocol: wl_display@1\.get_registry\(/ { connected = 1 }
        / protocol: xdg_surface@[0-9]+\.get_toplevel\(/ { toplevel = 1 }
        / protocol: xdg_surface@[0-9]+\.ack_configure\(/ && toplevel { acked = 1 }
        / protocol: wl_surface@[0-9]+\.attach\(@/ && acked { attached[surface($0)] = 1 }
        / protocol: wl_surface@[0-9]+\.commit\(/ && attached[surface($0)] { mapped = 1 }
        function surface(line) {
            match(line, /wl_surface@[0-9]+/)
            return substr(line, RSTART, RLENGTH)
        }
        END {
            if (mapped) print "mapped"
            else if (connected) print "connected, not mapped"
            else print "never connected"
        }
    ' "$1"
}

if [[ ${1:-} == --classify ]]; then
    classify "${2:?smoke.sh --classify LOG}"
    exit
fi

cd "$(dirname "${BASH_SOURCE[0]}")/.."
source scripts/lib.sh

# Each name and its candidate commands: the first installed one is run.
apps=(
    "foot|foot"
    "alacritty|alacritty"
    "ghostty|ghostty --gtk-single-instance=false"
    "firefox|firefox --no-remote --profile @profile@"
    "gtk|gtk4-demo|zenity --info --text=xic"
    "qt|kcalc|qt6ct|dolphin --new-window"
    "gamescope|gamescope -- true"
)

seconds=${XIC_SMOKE_SECONDS:-8}
cargo build --bins
target=$(target_dir)
runtime=$(mktemp -d "${XDG_RUNTIME_DIR:?}/xic-smoke.XXXXXX")
mkdir "$runtime/profile"
xic_pid=
client_pid=

stop() {
    [[ -z $client_pid ]] || kill -- -"$client_pid" 2>/dev/null || true
    [[ -z $xic_pid ]] || kill "$xic_pid" 2>/dev/null || true
    wait 2>/dev/null || true
    client_pid= xic_pid=
}
trap 'stop; rm -rf "$runtime"' EXIT
trap 'exit 130' INT TERM

# try NAME COMMAND...: one client against a fresh xic.
try() {
    local name=$1 log=$runtime/$1.log socket verdict _
    shift
    XIC_DEBUG=protocol start_xic "$target/debug/xic" "$runtime" "$log"
    if ! socket=$(xic_socket "$runtime"); then
        verdict="never connected (xic opened no socket)"
    else
        set -m
        client "$socket" "$@" >"$runtime/$name.client" 2>&1 &
        client_pid=$!
        set +m
        for _ in $(seq $((seconds * 5))); do
            verdict=$(classify "$log")
            [[ $verdict == mapped ]] && break
            kill -0 "$client_pid" 2>/dev/null || break
            sleep 0.2
        done
        verdict=$(classify "$log")
    fi
    stop
    printf '%-10s %-26s %s\n' "$name" "$1" "$verdict"
    [[ $verdict == mapped ]]
}

failed=0
for app in "${apps[@]}"; do
    IFS='|' read -r -a parts <<<"$app"
    name=${parts[0]}
    if (($# > 0)) && [[ " $* " != *" $name "* ]]; then
        continue
    fi
    found=
    for candidate in "${parts[@]:1}"; do
        read -r -a words <<<"${candidate//@profile@/$runtime/profile}"
        if command -v "${words[0]}" >/dev/null; then
            found=1
            try "$name" "${words[@]}" || failed=1
            break
        fi
    done
    [[ -n $found ]] || printf '%-10s %-26s %s\n' "$name" - "not installed"
done
exit "$failed"
