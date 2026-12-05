#!/usr/bin/env python3
"""The client latency-tty.sh has xic start on the tty: phases of
`xic-bench --latency` fullscreen while the user flicks the mouse, idle,
loaded, contended and with the pointer locked; then it ends xic.

    latency_tty.py XIC_BENCH NOTES XIC_PIDFILE"""

import os
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from latency_machine import busy, loads, schedule, waited  # noqa: E402

SECONDS = int(os.environ.get("XIC_LATENCY_PHASE", "12"))
# Name, load (None, True for SCHED_IDLE, "contended"), relative.
PHASES = [
    ("tty-idle", None, False),
    ("tty-loaded", True, False),
    ("tty-contended", "contended", False),
    ("tty-relative-idle", None, True),
    ("tty-relative-loaded", True, True),
]


def phase(bench, notes, xic, name, loaded, relative):
    command = [bench, "--latency", str(SECONDS)] + (["--relative"] if relative else [])
    with open(f"{notes}/{name}.responder", "w") as out, open(
        f"{notes}/{name}.responder.log", "w"
    ) as err:
        answering = subprocess.Popen(command + ["0", "0"], stdout=out, stderr=err)
        load = loads(xic if loaded == "contended" else None) if loaded else []
        try:
            watched = [xic, answering.pid]
            before, delays = busy(), waited(watched)
            answering.wait(SECONDS + 10)
            after, delayed = busy(), waited(watched)
            seen = schedule(watched + [l.pid for l in load[:1]])
        finally:
            for one in load:
                one.kill()
    with open(f"{notes}/{name}.machine", "w") as out:
        spent = (after[0] - before[0]) / max(1, after[1] - before[1])
        out.write(f"machine: {spent:.0%} of all CPUs busy, load {loaded or 'none'}\n")
        out.write("pid nice class: " + "; ".join(seen) + "\n")
        waits = [f"{n} {(delayed[p] - delays[p]) / 1e6:.1f} ms"
                 for n, p in zip(["xic", "window"], watched) if p in delays and p in delayed]
        out.write("waited for a CPU during the phase: " + ", ".join(waits) + "\n")


def main():
    bench, notes, pidfile = sys.argv[1:4]
    # The window and the loads at nice 10, as latency.py has them; xic keeps
    # its own, and contended loads take xic's.
    os.setpriority(os.PRIO_PROCESS, 0, max(10, os.getpriority(os.PRIO_PROCESS, 0)))
    xic = int(open(pidfile).read())
    time.sleep(2)
    for name, loaded, relative in PHASES:
        phase(bench, notes, xic, name, loaded, relative)
        time.sleep(1)
    os.kill(xic, signal.SIGTERM)


main()
