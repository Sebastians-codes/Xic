#!/usr/bin/env python3
"""The driver of scripts/frames.sh; run through e2e.sh in its place."""

import os
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import frames_report  # noqa: E402

from gi.repository import GLib  # noqa: E402

SHIFT, F = 42, 33
# What vkcube clears its picture to.
GREY = (0x33, 0x33, 0x33)
SECONDS = float(os.environ.get("XIC_FRAMES_SECONDS", "15"))
WIDTH, HEIGHT = 1920, 1080
# xic's nested window (config::NESTED_SIZE): gamescope gives one buffer of the
# output's size only when its sizes, inner and outer, are the output's.
OUTPUT = ("1280", "800")
# Each game: its command, and whether it asks for fullscreen itself.
GAMES = {
    "vkcube": (["vkcube", "--wsi", "wayland"], False),
    "gamescope": (
        ["gamescope", "-f", "-W", OUTPUT[0], "-H", OUTPUT[1], "-w", OUTPUT[0],
         "-h", OUTPUT[1], "--", "vkcube", "--wsi", "xcb"],
        True,
    ),
}


def now_us():
    return time.monotonic_ns() // 1000


class Frames(e2e.Session):
    def __init__(self, xic, run, keep, keys):
        super().__init__(xic, run, keep, "vulkan", keys)
        self.binary = xic
        self.game = None
        self.load = []
        self.phases = open(f"{keep}/phases.txt", "w")

    def dump(self):
        socket = f"{os.environ['XDG_RUNTIME_DIR']}/xic-wayland-0.sock"
        env = dict(os.environ, XIC_SOCKET=socket)
        done = subprocess.run(
            [self.binary, "dump"], env=env, capture_output=True, text=True, timeout=5
        )
        return done.stdout

    def start(self, name):
        command, _ = GAMES[name]
        env = dict(os.environ, WAYLAND_DISPLAY="wayland-0")
        env.pop("DISPLAY", None)
        with open(f"{self.keep}/{name}.log", "w") as log:
            self.game = subprocess.Popen(
                command, env=env, stdout=log, stderr=log, start_new_session=True
            )

    def running(self):
        if self.game.poll() is not None:
            raise e2e.Failed(f"the game ended with {self.game.returncode}")
        return self.alive()

    def stop(self):
        if self.game and self.game.poll() is None:
            os.killpg(self.game.pid, signal.SIGTERM)
            try:
                self.game.wait(5)
            except subprocess.TimeoutExpired:
                os.killpg(self.game.pid, signal.SIGKILL)
        self.game = None

    def fullscreen(self):
        self.keys.key(e2e.LOGO, 1)
        self.keys.key(SHIFT, 1)
        self.keys.tap(F)
        self.keys.key(SHIFT, 0)
        self.keys.key(e2e.LOGO, 0)
        self.keys.roundtrip()

    def loaded(self, on):
        """Every core busy at the lowest priority, as a build would be."""
        if on:
            for _ in range(os.cpu_count() or 1):
                # SCHED_IDLE as well: ananicy renices by name every 15 s,
                # and a niceness alone may not survive it.
                self.load.append(subprocess.Popen(
                    ["chrt", "--idle", "0", "nice", "-n", "19", "sh", "-c",
                     "while :; do :; done"],
                    start_new_session=True,
                ))
            return
        for busy in self.load:
            os.killpg(busy.pid, signal.SIGKILL)
            busy.wait()
        self.load = []

    def phase(self, name):
        begun = now_us()
        deadline = time.monotonic() + SECONDS
        while time.monotonic() < deadline:
            self.running()
            time.sleep(0.2)
        self.phases.write(f"{name} {begun} {now_us()}\n")
        self.phases.flush()
        self.sched(name)
        self.done(f"measured {name} for {SECONDS:.0f} s")

    def sched(self, name):
        """The niceness and scheduling class of what takes part, as they are
        at the end of stretch `name`: something may renice them meanwhile."""
        done = subprocess.run(
            ["ps", "-e", "-o", "pid,ni,cls,rtprio,comm"], capture_output=True, text=True
        )
        wanted = ("xic", "gamescope", "vkcube", "kwin_wayland", "sh")
        lines = done.stdout.splitlines()
        rows = [l for l in lines[1:] if l.split()[-1].startswith(wanted)]
        with open(f"{self.keep}/sched.txt", "a") as out:
            out.write(f"== {name}\n{lines[0]}\n" + "\n".join(rows) + "\n")

    def play(self, name):
        self.start(name)

        def pictured():
            return self.running() and e2e.count(e2e.screenshot(), GREY) >= e2e.WINDOW

        e2e.until(f"{name}'s picture", pictured, 30)
        if not GAMES[name][1]:
            self.keys.click(960, 540)
            self.fullscreen()
        e2e.until(f"{name} to be fullscreen", lambda: " fullscreen" in self.dump())
        self.done(f"{name} is fullscreen")
        # Shaders compiled, the window settled.
        time.sleep(2)
        self.phase(f"{name}-idle")
        self.loaded(True)
        time.sleep(1)
        try:
            self.phase(f"{name}-loaded")
        finally:
            self.loaded(False)
        self.stop()

    def check(self, games):
        for name in games:
            self.play(name)
        if self.said("[error]"):
            raise e2e.Failed("xic logged an error")

    def said(self, what):
        with open(self.log, errors="replace") as log:
            return log.read().count(what)

    def end(self):
        self.loaded(False)
        self.stop()
        super().end()


def main():
    xic, run, keep = sys.argv[1:4]
    games = sys.argv[4:] or list(GAMES)
    unknown = [g for g in games if g not in GAMES]
    if unknown:
        print(f"frames: no game {unknown[0]}; there are {', '.join(GAMES)}")
        sys.exit(2)
    runtime = os.environ["XDG_RUNTIME_DIR"]
    e2e.prepare(run)
    env = dict(
        os.environ,
        KWIN_WAYLAND_NO_PERMISSION_CHECKS="1",
        KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1",
    )
    command = f"kwin_wayland --virtual --width {WIDTH} --height {HEIGHT} --no-lockscreen"
    command += " --no-global-shortcuts --socket kwin"
    with open(f"{keep}/kwin.log", "w") as log:
        kwin = subprocess.Popen(command.split(), env=env, stdout=log, stderr=log)
    failed = False
    session = None
    try:
        e2e.until("KWin's socket", lambda: os.path.exists(f"{runtime}/kwin"))
        keys = e2e.Input(f"{runtime}/kwin")
        os.environ["XIC_DEBUG"] = "frames"
        session = Frames(xic, run, keep, keys)
        session.check(games)
    except (e2e.Failed, OSError, subprocess.TimeoutExpired, GLib.Error) as error:
        failed = True
        print(f"e2e: FAIL frames: {error}", flush=True)
    finally:
        if session:
            session.end()
        kwin.kill()
        kwin.wait(5)
    if session and not failed:
        session.phases.close()
        sys.argv = ["frames_report.py", session.log, f"{keep}/phases.txt"]
        with open(f"{keep}/report.txt", "w") as out:
            saved, sys.stdout = sys.stdout, out
            try:
                frames_report.main()
            finally:
                sys.stdout = saved
        print(open(f"{keep}/report.txt").read())
    print(f"e2e: {'FAIL' if failed else 'PASS'}, logs in {keep}")
    sys.exit(1 if failed else 0)


main()
