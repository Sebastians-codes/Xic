#!/usr/bin/env bash
# The memory we own: the Private_* lines of a process's smaps_rollup (RSS
# would include the mapped GPU driver). Usage: mem.sh [PID]; default: xic.
# XIC_PROC replaces /proc, for tests.
set -euo pipefail
proc=${XIC_PROC:-/proc}

pid=${1:-}
if [[ -z $pid ]]; then
    pid=$(pgrep -x -n xic) || { echo "mem.sh: no running xic; give a PID" >&2; exit 1; }
fi
file=$proc/$pid/smaps_rollup
[[ $pid =~ ^[0-9]+$ && -r $file ]] || { echo "mem.sh: cannot read $file" >&2; exit 1; }

awk '
    /^Private_/ { print; total += $2; seen = 1 }
    END {
        if (!seen) { print "mem.sh: no Private_ lines" > "/dev/stderr"; exit 1 }
        printf "Private total: %d kB (%.1f MiB)\n", total, total / 1024
    }
' "$file"
