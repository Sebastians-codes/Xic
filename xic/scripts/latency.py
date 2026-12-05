#!/usr/bin/env python3
"""The driver of scripts/latency.sh; run through e2e.sh in its place.

xic runs nested in a headless KWin of its own with XIC_DEBUG=latency, and
`xic-bench --latency` answers each pointer motion with a picture. Motion is
faked through KWin, each one noted on CLOCK_MONOTONIC as it is sent. Phases:
single motions apart (sparse) and a flood at 8 kHz, each with the machine
idle, with every core loaded at the lowest priority (SCHED_IDLE) and
contended (two busy loops a core at xic's own nice). Sparse, the window answers each
motion at once (and once more paced by frame callbacks, as a game with vsync
does); flooded, it is paced. latency_report.py puts the
lines together into one report."""

import os
import random
import shutil
import struct
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import latency_report  # noqa: E402
from latency_machine import busy, loads, schedule, waited  # noqa: E402

from gi.repository import GLib  # noqa: E402

MOTION, MOTION_ABSOLUTE = 1, 9
SPARSE = int(os.environ.get("XIC_LATENCY_SPARSE", "150"))
FLOOD_RATE = int(os.environ.get("XIC_LATENCY_RATE", "8000"))
FLOOD_SECONDS = float(os.environ.get("XIC_LATENCY_FLOOD", "2"))
# Where the motion goes: across the middle of the nested window.
LEFT, TOP, ACROSS = 660, 540, 600


class Latency(e2e.Session):
    def responder(self, name, seconds, relative, paced):
        """xic-bench answering motion fullscreen, for `seconds`."""
        env = dict(os.environ, WAYLAND_DISPLAY="wayland-0")
        command = [self.bench, "--latency", str(int(seconds))]
        command += ["--relative"] if relative else []
        command += ["--paced"] if paced else []
        command += ["1920", "1080"]
        out = open(f"{self.keep}/{name}.responder", "w")
        err = open(f"{self.keep}/{name}.responder.log", "w")
        return subprocess.Popen(command, env=env, stdout=out, stderr=err)

    def commits(self):
        with open(self.log, errors="replace") as log:
            return log.read().count(" commit ")

    def phase(self, name, flood, loaded, relative=False, paced=None):
        """A phase; the window answers at once unless `paced`, which a flood
        is by default: a game draws at its own rate, not the mouse's."""
        paced = flood if paced is None else paced
        seconds = 3 + (FLOOD_SECONDS if flood else SPARSE * 0.03)
        before = self.commits()
        answering = self.responder(name, seconds + 2, relative, paced)
        load = []
        try:
            e2e.until(f"{name}: the window's first picture", lambda: self.commits() > before, 10)
            # The click focuses it, and with --relative its lock takes hold.
            self.keys.click(LEFT, TOP)
            time.sleep(0.5)
            if loaded:
                load = loads(self.xic.pid if loaded == "contended" else None)
                time.sleep(0.3)
            watched = [self.xic.pid, answering.pid, self.kwin]
            before, delays = busy(), waited(watched)
            sent = (flood_of if flood else sparse)(self.keys, relative)
            after, delayed = busy(), waited(watched)
            pids = [self.xic.pid, answering.pid, os.getpid(), self.kwin] + [l.pid for l in load]
            seen = schedule(pids[:4] + pids[4:5])
            with open(f"{self.keep}/{name}.machine", "w") as out:
                spent = (after[0] - before[0]) / max(1, after[1] - before[1])
                load_average = open("/proc/loadavg").read().split()[0]
                said = {True: ", with a load on every core",
                        "contended": ", with two loads a core at xic's own nice"}
                out.write(f"machine: {spent:.0%} of all CPUs busy, load average {load_average}"
                          f"{said.get(loaded, '')}\n")
                out.write("pid nice class: " + "; ".join(seen) + "\n")
                names = {self.xic.pid: "xic", answering.pid: "window", self.kwin: "kwin"}
                waits = [f"{names[p]} {(delayed[p] - delays[p]) / 1e6:.1f} ms"
                         for p in watched if p in delays and p in delayed]
                out.write("waited for a CPU during the phase: " + ", ".join(waits) + "\n")
        finally:
            for one in load:
                one.kill()
        if answering.wait(seconds + 10) != 0:
            raise e2e.Failed(f"{name}: xic-bench ended with {answering.returncode}")
        with open(f"{self.keep}/{name}.inject", "w") as out:
            out.writelines(f"inject {ns} {i} {x} {y}\n" for i, (ns, x, y) in enumerate(sent))
        self.done(f"{name}: {len(sent)} motions sent")

    def check(self):
        self.bench = os.environ["XIC_BENCH"]
        self.keys.click(960, 540)
        time.sleep(0.5)
        phases = {
            "sparse-idle": dict(flood=False, loaded=False),
            "sparse-loaded": dict(flood=False, loaded=True),
            "sparse-paced-idle": dict(flood=False, loaded=False, paced=True),
            "sparse-contended": dict(flood=False, loaded="contended"),
            "flood-idle": dict(flood=True, loaded=False),
            "flood-loaded": dict(flood=True, loaded=True),
            "flood-contended": dict(flood=True, loaded="contended"),
            "relative-flood-idle": dict(flood=True, loaded=False, relative=True),
        }
        default = [p for p in phases if p != "relative-flood-idle"]
        if os.environ.get("XIC_LATENCY_RELATIVE"):
            default.append("relative-flood-idle")
        chosen = os.environ.get("XIC_LATENCY_PHASES", "").split()
        for name in chosen or default:
            if name not in phases:
                raise e2e.Failed(f"no phase {name}; there are {', '.join(phases)}")
            self.phase(name, **phases[name])
        if self.said("[error]"):
            raise e2e.Failed("xic logged an error")

    def said(self, what):
        with open(self.log, errors="replace") as log:
            return log.read().count(what)


# Each journal hog: a small write and an fsync, again and again, into a
# file of its own that never grows: a commit of the disk's journal each time,
# few bytes.
HOG = """
import os, sys
fd = os.open(sys.argv[1], os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
block = b"x" * 4096
while True:
    os.pwrite(fd, block, 0)
    os.fsync(fd)
"""
HOGS = int(os.environ.get("XIC_LATENCY_HOGS", "4"))


def journal_hogs(folder):
    """Writers that keep the journal of `folder`'s file system committing."""
    os.makedirs(folder, exist_ok=True)
    return [
        subprocess.Popen([sys.executable, "-I", "-c", HOG, f"{folder}/hog{n}"])
        for n in range(HOGS)
    ]


def motion(keys, i, relative):
    if relative:
        # Back and forth, so the pointer goes nowhere.
        dx = 3 if i % 2 == 0 else -3
        keys.send(keys.fake, MOTION, struct.pack("ii", dx * 256, 0))
        return dx, 0
    # Never where the click left the pointer, which would be no motion.
    x = LEFT + (i + 1) * 7 % ACROSS
    keys.send(keys.fake, MOTION_ABSOLUTE, struct.pack("ii", x * 256, TOP * 256))
    return x, TOP


def sparse(keys, relative):
    """Single motions 20 to 40 ms apart, at no fixed phase to the display."""
    sent = []
    for i in range(SPARSE):
        at = time.monotonic_ns()
        x, y = motion(keys, i, relative)
        sent.append((at, x, y))
        time.sleep(random.uniform(0.020, 0.040))
    keys.roundtrip()
    return sent


def flood_of(keys, relative):
    """Motion at FLOOD_RATE for FLOOD_SECONDS, sent on time or as soon after
    as KWin takes it."""
    sent = []
    period = 1_000_000_000 // FLOOD_RATE
    start = time.monotonic_ns()
    count = int(FLOOD_RATE * FLOOD_SECONDS)
    for i in range(count):
        due = start + i * period
        while time.monotonic_ns() < due:
            pass
        at = time.monotonic_ns()
        x, y = motion(keys, i, relative)
        sent.append((at, x, y))
    keys.roundtrip()
    return sent


# The run's own nice, inherited by KWin, xic, the window and the loads: a bare
# run stays below the user's work, and "contended" loads only that level.
# Set here, in python, which ananicy has no rule for; a shell's nice would
# be reset by name within seconds.
NICE = 10


def main():
    xic, run, keep = sys.argv[1:4]
    os.setpriority(os.PRIO_PROCESS, 0, max(NICE, os.getpriority(os.PRIO_PROCESS, 0)))
    runtime = os.environ["XDG_RUNTIME_DIR"]
    e2e.prepare(run)
    env = dict(
        os.environ,
        KWIN_WAYLAND_NO_PERMISSION_CHECKS="1",
        KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1",
    )
    command = "kwin_wayland --virtual --width 1920 --height 1080 --no-lockscreen"
    command += " --no-global-shortcuts --socket kwin"
    with open(f"{keep}/kwin.log", "w") as log:
        kwin = subprocess.Popen(command.split(), env=env, stdout=log, stderr=log)
    failed = False
    session = None
    try:
        e2e.until("KWin's socket", lambda: os.path.exists(f"{runtime}/kwin"))
        keys = e2e.Input(f"{runtime}/kwin")
        os.environ["XIC_DEBUG"] = "latency"
        # Everything noted goes to the run's folder, in memory, until the end:
        # a write to a disk can block for most of a second when the machine
        # is busy, which would hold xic's loop up and be measured as latency.
        notes = f"{run}/notes"
        # Asked for a busy disk: xic's log is written there, beside writers
        # that keep its journal committing, to see whether that holds xic up.
        disk = os.environ.get("XIC_LATENCY_DISK")
        if disk:
            notes = f"{disk}/notes"
        os.makedirs(notes, exist_ok=True)
        hogs = journal_hogs(disk) if disk else []
        session = Latency(xic, run, notes, os.environ.get("XIC_RENDERER", "vulkan"), keys)
        session.kwin = kwin.pid
        session.check()
    except (e2e.Failed, OSError, subprocess.TimeoutExpired, GLib.Error) as error:
        failed = True
        print(f"latency: FAIL: {error}", flush=True)
    finally:
        for hog in hogs:
            hog.kill()
        if session:
            session.end()
            for name in os.listdir(session.keep):
                shutil.copy2(f"{session.keep}/{name}", keep)
        kwin.kill()
        kwin.wait(5)
    if not failed:
        latency_report.main([keep, f"{keep}/{os.path.basename(session.log)}"])
    print(f"latency: {'FAIL' if failed else 'done'}, logs in {keep}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
