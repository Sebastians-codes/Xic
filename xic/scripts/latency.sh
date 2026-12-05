#!/usr/bin/env bash
# Input-to-picture latency, nested: xic in a headless KWin of its own, as
# e2e.sh has it, traced with XIC_DEBUG=latency, and a window that answers
# each pointer motion with a picture (xic-bench --latency). Motion is faked
# through KWin and stamped as it is sent; latency_report.py follows it
# through every stage on one clock. Phases: single motions apart and an
# 8 kHz flood: idle, with every core loaded at SCHED_IDLE, and contended by
# two busy loops a core at xic's own nice. About a minute.
# It runs at nice 10, everything it starts too (KWin makes itself realtime).
# Nothing appears on the current desktop.
#   latency.sh
#   XIC_LATENCY_SPARSE=N      motions in a sparse phase (default 150)
#   XIC_LATENCY_RATE=HZ       the flood's rate (default 8000)
#   XIC_LATENCY_FLOOD=SECONDS the flood's length (default 2)
#   XIC_LATENCY_RELATIVE=1    also a flood of relative motion, pointer locked
#   XIC_RENDERER=cpu          the CPU renderer instead of Vulkan
#   XIC_LATENCY_PHASES="..."  only these phases, by name, in this order
#   XIC_LATENCY_DISK=DIR      xic's log and the notes in DIR, a folder on a
#                             disk, beside XIC_LATENCY_HOGS (4) writers that
#                             fsync 4 KiB again and again: a busy journal
#   XIC_E2E_XIC=BINARY        another build of xic, to compare
# Needs e2e.sh's tools. Logs and the report stay in $XIC_E2E_DIR (default
# ~/.cache/xic/latency); latency_report.py DIR XIC_LOG reports again.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
source "$here/lib.sh"
(cd "$here/.." && cargo build --release --bin xic-bench)
XIC_BENCH=$(cd "$here/.." && target_dir)/release/xic-bench
export XIC_BENCH
export XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/latency}
mkdir -p "$XIC_E2E_DIR"
rm -f "$XIC_E2E_DIR"/*.responder "$XIC_E2E_DIR"/*.inject "$XIC_E2E_DIR"/*.responder.log \
    "$XIC_E2E_DIR"/*.machine
export XIC_E2E_DRIVER=latency.py XIC_E2E_LIMIT=${XIC_E2E_LIMIT:-120}
exec "$here/e2e.sh"
