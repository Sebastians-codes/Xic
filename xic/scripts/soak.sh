#!/usr/bin/env bash
# The soak: xic nested in a headless KWin of its own, as e2e.sh has it, under
# load for minutes or hours: gamescope with vkcube, a fullscreen vkcube, a foot that never
# stops printing, a browser playing a video, and windows opened, fullscreened,
# closed and killed in a loop. Every while the churn rests and xic's memory,
# descriptors, GPU memory and the pacing a fresh window gets are written to a
# CSV. Fails on growth, stalls, errors or xic ending. Nothing appears on the
# current desktop.
#   soak.sh [HOURS]          default 0.15 (about ten minutes); it loads the
#                            machine, so longer only when asked for
#   soak.sh --judge CSV      only the verdict on a CSV a run wrote
#   XIC_SOAK_EVERY=SECONDS   between samples, default 30
#   XIC_SOAK_LIMITS=...      such as "private_mib_per_hour=20 fds_noise=4 widest_ms=250"
# Needs e2e.sh's tools, gamescope, vkcube, ffmpeg and a Brave. Logs, the CSV
# and screenshots stay in $XIC_E2E_DIR (default ~/.cache/xic/soak).
set -euo pipefail
here=$(dirname "${BASH_SOURCE[0]}")

if [[ ${1:-} == --judge ]]; then
    exec python3 -I "$here/soak_judge.py" "${2:?soak.sh --judge CSV}"
fi
# Whoever works on the machine comes first: the build and the run give way, in
# the idle scheduling class. A nice value would not hold: ananicy-cpp sets bash's
# anew. So on a busy machine a stall may be the machine's and not xic's.
chrt --idle -p 0 $$
hours=${1:-0.15}
[[ $hours =~ ^[0-9]*\.?[0-9]+$ && ! $hours =~ ^[0.]+$ ]] || {
    echo "soak: $hours is no number of hours above 0" >&2
    exit 2
}
for tool in gamescope vkcube ffmpeg nvidia-smi; do
    command -v "$tool" >/dev/null || { echo "soak: $tool is not installed" >&2; exit 2; }
done
command -v brave-origin >/dev/null || command -v brave >/dev/null ||
    { echo "soak: no Brave is installed" >&2; exit 2; }
(cd "$here/.." && cargo build --release --bin xic-bench)
seconds=$(awk -v h="$hours" 'BEGIN { printf "%d", h * 3600 }')
export XIC_E2E_DRIVER=soak.py
export XIC_E2E_DIR=${XIC_E2E_DIR:-$HOME/.cache/xic/soak}
# The run, its start, its end and some to spare.
export XIC_E2E_LIMIT=$((seconds + 600))
export XIC_SOAK_SECONDS=$seconds
exec "$here/e2e.sh"
