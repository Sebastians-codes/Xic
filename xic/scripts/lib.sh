# Shared by dev.sh and smoke.sh: building, and running xic nested with a
# runtime directory of its own, so that the only socket in it is xic's.
# Sourced, not run.

target_dir() {
    cargo metadata --format-version 1 --no-deps |
        sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p'
}

# The host compositor's socket as an absolute path.
host_display() {
    local display=${WAYLAND_DISPLAY:?"no host compositor: WAYLAND_DISPLAY is not set"}
    [[ $display == /* ]] || display=${XDG_RUNTIME_DIR:?}/$display
    printf '%s\n' "$display"
}

# start_xic BINARY RUNTIME LOG [ARGS...]: sets xic_pid. LOG "-" leaves xic's
# output where ours goes (reopening /dev/stderr would truncate a redirected one).
start_xic() {
    local binary=$1 runtime=$2 log=$3
    shift 3
    local host
    host=$(host_display)
    # A killed xic leaves its socket behind, and xic_socket must not find that
    # one before the new xic has made its own.
    rm -f "$runtime"/wayland-*
    if [[ $log == - ]]; then
        XDG_RUNTIME_DIR=$runtime WAYLAND_DISPLAY=$host "$binary" "$@" &
    else
        XDG_RUNTIME_DIR=$runtime WAYLAND_DISPLAY=$host "$binary" "$@" >"$log" 2>&1 &
    fi
    xic_pid=$!
}

# Waits for xic's socket and prints its path; fails if xic ends or opens none.
xic_socket() {
    local runtime=$1 socket _
    for _ in $(seq 30); do
        for socket in "$runtime"/wayland-*; do
            if [[ -S $socket ]]; then
                printf '%s\n' "$socket"
                return 0
            fi
        done
        kill -0 "$xic_pid" 2>/dev/null || return 1
        sleep 0.1
    done
    return 1
}

# Runs a client against xic's socket only: no X display and no other session
# bus to hand its window to.
client() {
    local socket=$1
    shift
    local bus=()
    command -v dbus-run-session >/dev/null && bus=(dbus-run-session --)
    env -u DISPLAY WAYLAND_DISPLAY="$socket" GDK_BACKEND=wayland \
        QT_QPA_PLATFORM=wayland MOZ_ENABLE_WAYLAND=1 "${bus[@]}" "$@"
}
