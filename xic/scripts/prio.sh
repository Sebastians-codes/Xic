#!/usr/bin/env bash
# Lets a dev build of xic have a high priority Vulkan queue: gives it
# CAP_SYS_NICE, which the GPU drivers ask for, through sudo. The capability is
# the file's, so every rebuild drops it: run this again after each build. xic
# logs at start which priority it got. The installed xic gets it from fedup.
# Such a binary runs in secure-execution mode: perf, strace and gdb cannot
# attach to it without root, it leaves no core, and LD_* and the Vulkan
# loader's VK_* paths are ignored. To debug or profile it, take the capability
# off first (`sudo setcap -r BINARY`).
#   prio.sh [BINARY]   default: the release build (cargo build --release)
# XIC_SETCAP replaces `sudo setcap`, for tests.
set -euo pipefail

binary=${1:-}
if [[ -z $binary ]]; then
    cd "$(dirname "${BASH_SOURCE[0]}")/.."
    source scripts/lib.sh
    target=$(target_dir) || {
        echo "prio.sh: cargo cannot say where the build is; give the binary" >&2
        exit 1
    }
    binary=$target/release/xic
fi
[[ -f $binary && -x $binary ]] || {
    echo "prio.sh: no binary at $binary; build it first" >&2
    exit 1
}
# setcap takes no symlink.
binary=$(realpath -- "$binary")

setcap=(sudo setcap)
if [[ -n ${XIC_SETCAP:-} ]]; then
    setcap=("$XIC_SETCAP")
elif ((EUID == 0)); then
    setcap=(setcap)
fi
"${setcap[@]}" cap_sys_nice=ep "$binary"
echo "prio.sh: $binary has CAP_SYS_NICE until it is built again; then run this again"
