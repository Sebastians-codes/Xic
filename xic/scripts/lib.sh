# Shared by the scripts: building, and running xic nested with a runtime
# directory of its own, so that the only socket in it is xic's. Sourced, not
# run.

# A terminal of the live session hands down its xic's socket and what belongs
# to its login: whatever starts an xic of its own calls this first, so that
# nothing it runs can reach the live one. measure-game.sh and profile-game.sh
# are meant for the live one and do not.
leave_live_session() {
    unset XIC_SOCKET XIC_LIVE XIC_READY_MARK XIC_LOCK_AT_START
    # Empty: no note of open windows. On a terminal xic would else open the
    # user's own again, and write over their session's note.
    export XIC_REOPEN_FILE=
}

target_dir() {
    cargo metadata --format-version 1 --no-deps |
        sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p'
}

# run_folder BASE: a new folder under BASE for one run's logs, printed, so that
# runs beside each other keep apart. Those over a day old are deleted.
run_folder() {
    mkdir -p "$1"
    find "$1" -mindepth 1 -maxdepth 1 -type d -name 'run.*' -mmin +1440 \
        -exec rm -rf {} + 2>/dev/null || true
    mktemp -d "$1/run.XXXXXX"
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

# end_all TARGET: ends a process, or with -PGID a whole group: asked first, and
# killed if anything of it is still there two seconds later. By number, so that
# nothing need be readable of it: kwin_wayland has a file capability, which
# hides its environment.
end_all() {
    local _
    kill -TERM -- "$1" 2>/dev/null || return 0
    for _ in $(seq 20); do
        kill -0 -- "$1" 2>/dev/null || return 0
        sleep 0.1
    done
    kill -KILL -- "$1" 2>/dev/null || true
}

# in_group SECONDS COMMAND...: runs COMMAND in a process group of its own, for
# at most SECONDS (status 124 if it took longer), and then ends whatever of the
# group is left. A script that can be interrupted calls end_group as it exits.
group=
in_group() {
    local limit=$1 status=0
    shift
    # `timeout` makes the group, named by its own process id.
    timeout -k 5 "$limit" "$@" &
    group=$!
    wait "$group" || status=$?
    end_group
    return "$status"
}

end_group() {
    [[ -n $group ]] || return 0
    end_all "-$group"
    # Interrupted before there was a group: the one process.
    end_all "$group"
    group=
}

# Whether, by the dump on standard input, the focused window is fullscreen.
fullscreen_focused() {
    awk '/^workspace/ {on = /^workspace\*/} on && /^  column\*/ {found = /fullscreen/} END {exit !found}'
}
