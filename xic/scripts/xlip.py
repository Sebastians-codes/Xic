#!/usr/bin/env python3
"""The driver of scripts/xlip.sh; run through e2e.sh in its place."""

import glob
import os
import struct
import subprocess
import sys
import time
import urllib.parse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402

REPO = os.path.realpath(f"{os.path.dirname(os.path.abspath(__file__))}/../..")
XIQ = f"{REPO}/xiq/target/release/xiq"
ESCAPE, DELETE, ONE, ZERO, F = 1, 111, 2, 11, 33
# The middle of the player, on KWin's screen, and the terminal above it.
PLAYER, TERMINAL = (696, 553), (700, 260)


def clips(folder):
    """Three clips as xic saves them, the last a second apart in time."""
    os.makedirs(folder)
    for i in range(3):
        path = f"{folder}/Overwatch 2026-12-2{i} 21-0{i}-16.mp4"
        source = f"testsrc2=s=2560x1600:r=60:d=6,hue=h={i * 100}"
        make = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", source]
        make += ["-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-b:v", "40M", path]
        subprocess.run(make, check=True, timeout=60)
        os.utime(path, (time.time() - 100 + i, time.time() - 100 + i))


class Xlip:
    def __init__(self, session, keys, keep, folder):
        self.session, self.keys, self.keep, self.folder = session, keys, keep, folder
        self.env = dict(os.environ, WAYLAND_DISPLAY="wayland-0")

    def shot(self, name):
        shot = e2e.screenshot()
        e2e.save(shot, f"{self.keep}/{name}.ppm")
        return shot

    def ask(self, *what):
        done = subprocess.run([XIQ, *what], env=self.env, capture_output=True, text=True, timeout=5)
        return done.stdout.strip()

    def open(self):
        e2e.until("xlip to open", lambda: self.ask("xlip") == "open")
        # Risen, with its first pictures.
        time.sleep(1.5)

    def paste(self):
        # xic's own socket for portals, where no focus is needed to read it.
        sockets = glob.glob(f"{os.environ['XDG_RUNTIME_DIR']}/xic-*-portal/*")
        env = dict(self.env, WAYLAND_DISPLAY=next(s for s in sockets if os.path.exists(s) and not os.path.isfile(s)))
        paste = ["wl-paste", "--no-newline", "--type", "text/uri-list"]
        return subprocess.run(paste, env=env, capture_output=True, text=True, timeout=5).stdout

    def drag(self, start, end):
        def move(x, y):
            self.keys.send(self.keys.fake, 9, struct.pack("ii", int(x) * 256, int(y) * 256))
            self.keys.roundtrip()
            time.sleep(0.02)

        move(*start)
        self.keys.send(self.keys.fake, 2, struct.pack("II", e2e.LEFT_BUTTON, 1))
        for i in range(1, 21):
            move(*(a + (b - a) * i / 20 for a, b in zip(start, end)))
        time.sleep(0.6)
        self.shot("drag")
        move(end[0] + 3, end[1])
        self.keys.send(self.keys.fake, 2, struct.pack("II", e2e.LEFT_BUTTON, 0))
        self.keys.roundtrip()

    def check(self):
        self.open()
        still = self.shot("open")
        self.session.done("xlip opened")
        self.keys.tap(e2e.SPACE)
        time.sleep(1.5)
        if self.shot("playing")[3] == still[3]:
            raise e2e.Failed("nothing plays")
        self.keys.tap(e2e.SPACE)
        self.session.done("a clip plays")

        self.keys.tap(F)
        time.sleep(0.5)
        self.keys.tap(e2e.SPACE)
        time.sleep(1.2)
        self.shot("large")
        self.keys.tap(e2e.SPACE)
        self.keys.tap(ESCAPE)
        self.session.done("and large")

        self.keys.tap(ONE)
        self.keys.tap(ZERO)
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.folder}/Shared/*.mp4"), 40)[0]
        size = os.path.getsize(made)
        if not 1_000_000 < size <= 10_000_000:
            raise e2e.Failed(f"the copy is {size} bytes")
        link = "file://" + urllib.parse.quote(made)
        e2e.until("the copy on the clipboard", lambda: self.paste().strip() == link)
        time.sleep(0.5)
        self.shot("made")
        self.session.done(f"a copy of {size / 1e6:.1f} MB was made and copied")

        # Onto a terminal, which writes down what is dropped on it.
        self.drag(PLAYER, TERMINAL)
        dropped = f"{os.environ['HOME']}/dropped"
        # The terminal pastes it once it has read it.
        time.sleep(1)
        self.keys.tap(e2e.ENTER)

        def landed():
            return os.path.exists(dropped) and os.path.basename(made) in open(dropped).read()

        try:
            e2e.until("the clip to land in the terminal", landed, 5)
        except e2e.Failed:
            got = open(dropped).read() if os.path.exists(dropped) else None
            raise e2e.Failed(f"the terminal got {got!r}") from None
        self.session.done("it was dragged onto a terminal")

        self.open()
        before = set(glob.glob(f"{self.folder}/*.mp4"))
        self.keys.tap(DELETE)
        time.sleep(0.5)
        self.shot("asked")
        if set(glob.glob(f"{self.folder}/*.mp4")) != before:
            raise e2e.Failed("a clip went without an answer")
        self.keys.tap(e2e.ENTER)
        e2e.until("a clip to go", lambda: len(glob.glob(f"{self.folder}/*.mp4")) == 2)
        self.keys.tap(ESCAPE)
        time.sleep(1)
        self.shot("closed")
        self.session.done("one was deleted, once it was said again")
        left = [t for t in glob.glob(f"/proc/{self.bar()}/task/*/comm") if "xlip" in open(t).read()]
        if left:
            raise e2e.Failed("xlip's threads are left once it is closed")

    def bar(self):
        found = subprocess.run(["pgrep", "-g", str(os.getpgrp()), "-x", "xiq"], capture_output=True, text=True)
        return found.stdout.split()[0]


def main():
    xic, run, keep, *_ = sys.argv[1:]
    runtime, home = os.environ["XDG_RUNTIME_DIR"], os.environ["HOME"]
    e2e.prepare(run)
    for name in ("brightnessctl", "wpctl", "wlsunset", "pactl"):
        with open(f"{run}/bin/{name}", "w") as out:
            out.write("#!/bin/sh\nexit 1\n")
        os.chmod(f"{run}/bin/{name}", 0o755)
    with open(f"{run}/bin/xiq", "w") as out:
        out.write(f'#!/bin/sh\nexec "{XIQ}" "$@" 2>>"{keep}/xiq.log"\n')
    os.environ.pop("XDG_VIDEOS_DIR", None)
    os.environ["XDG_STATE_HOME"] = f"{home}/.local/state"
    folder = f"{home}/Videos/Clips"
    clips(folder)
    command = "kwin_wayland --virtual --width 1920 --height 1080 --no-lockscreen"
    command += " --no-global-shortcuts --socket kwin"
    env = dict(os.environ, KWIN_WAYLAND_NO_PERMISSION_CHECKS="1", KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1")
    with open(f"{keep}/kwin.log", "w") as log:
        kwin = subprocess.Popen(command.split(), env=env, stdout=log, stderr=log)
    session, failed = None, None
    try:
        e2e.until("KWin's socket", lambda: os.path.exists(f"{runtime}/kwin"))
        keys = e2e.Input(f"{runtime}/kwin")
        session = e2e.Session(xic, run, keep, "vulkan", keys)
        shell = ["foot", "sh", "-c", f'read -r line; echo "$line" >"{home}/dropped"; sleep 60']
        with open(f"{keep}/foot.log", "w") as log:
            subprocess.Popen(shell, env=dict(os.environ, WAYLAND_DISPLAY="wayland-0"), stderr=log)
        e2e.until("a terminal", lambda: session.shows("foot"))
        Xlip(session, keys, keep, folder).check()
        if "panicked" in open(f"{keep}/xiq.log").read():
            raise e2e.Failed("xiq panicked")
    except (e2e.Failed, OSError, subprocess.SubprocessError) as error:
        failed = error
        try:
            e2e.save(e2e.screenshot(), f"{keep}/failed.ppm")
        except Exception:
            pass
    finally:
        if session:
            session.end()
        kwin.kill()
        kwin.wait(5)
    print(f"xlip: {f'FAIL {failed}' if failed else 'PASS'}, pictures in {keep}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
