#!/bin/sh
# Gives the installed xic CAP_SYS_NICE, which its high priority Vulkan queue
# needs; install-built.sh runs it after every install, as that replaces the
# file.
#   xic-cap.sh            set it (sudo)
#   xic-cap.sh --check    succeeds if there is nothing to do: it has it, or
#                         there is no xic to give it to
set -eu
xic=$HOME/.local/bin/xic
if [ "${1-}" = --check ]; then
    [ -x "$xic" ] || exit 0
    getcap "$xic" | grep -q cap_sys_nice
    exit
fi
exec sudo setcap cap_sys_nice=ep "$xic"
