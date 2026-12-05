"""What latency.sh and latency-tty.sh load the machine with and note of it:
busy loops, CPU time spent, and each process's priority and wait for a CPU.
Imported, not run."""

import os
import subprocess
import sys


def loads(equal_to=None):
    """A busy loop on every core, at the lowest priority: SCHED_IDLE, which
    ananicy's renicing by name does not undo. With `equal_to` a process, two
    on every core instead, at that process's own nice value: contention, as
    a game's own threads or a build give."""
    spin = [sys.executable, "-I", "-c", "while True: pass"]
    cores = os.cpu_count() or 1
    if equal_to is None:
        return [subprocess.Popen(["chrt", "--idle", "0"] + spin) for _ in range(cores)]
    nice = os.getpriority(os.PRIO_PROCESS, equal_to)

    def same():
        os.setpriority(os.PRIO_PROCESS, 0, nice)

    return [subprocess.Popen(spin, preexec_fn=same) for _ in range(2 * cores)]


def busy():
    """The CPU time spent and all of it, from /proc/stat, in ticks."""
    with open("/proc/stat") as stat:
        ticks = [int(t) for t in stat.readline().split()[1:]]
    idle = ticks[3] + ticks[4]
    return sum(ticks) - idle, sum(ticks)


def waited(pids):
    """How long each process has waited for a CPU, in ns (schedstat)."""
    found = {}
    for pid in pids:
        try:
            with open(f"/proc/{pid}/schedstat") as stat:
                found[pid] = int(stat.read().split()[1])
        except (OSError, IndexError, ValueError):
            pass
    return found


def schedule(pids):
    """Each process's nice value and scheduling class, as ps has them."""
    pids = ",".join(str(p) for p in pids)
    done = subprocess.run(
        ["ps", "-o", "pid=,ni=,cls=,comm=", "-p", pids], capture_output=True, text=True
    )
    return [" ".join(l.split()) for l in done.stdout.splitlines()]
