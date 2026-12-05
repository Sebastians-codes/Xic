#!/usr/bin/env python3
"""The driver of scripts/gamescope.sh; run through e2e.sh in its place."""

import os
import signal
import struct
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402

from gi.repository import GLib  # noqa: E402

# What vkcube clears its picture to.
GREY = (0x33, 0x33, 0x33)
POINTER_MOTION = 1
MOTIONS = 200


class Gamescope(e2e.Session):
    def start(self):
        """gamescope in xic, its game an X11 one, as Steam's are."""
        env = dict(os.environ, WAYLAND_DISPLAY="wayland-0")
        env.pop("DISPLAY", None)
        command = "gamescope -f -g --force-grab-cursor -- vkcube --wsi xcb"
        with open(f"{self.keep}/gamescope.log", "w") as log:
            self.game = subprocess.Popen(
                command.split(), env=env, stdout=log, stderr=log, start_new_session=True
            )

    def running(self):
        if self.game.poll() is not None:
            raise e2e.Failed(f"gamescope ended with {self.game.returncode}")
        return self.alive()

    def said(self, what, since=0):
        """How often xic's protocol trace has `what`."""
        with open(self.log, errors="replace") as log:
            log.seek(since)
            return log.read().count(what)

    def dump(self):
        socket = f"{os.environ['XDG_RUNTIME_DIR']}/xic-wayland-0.sock"
        env = dict(os.environ, XIC_SOCKET=socket)
        done = subprocess.run(
            [self.binary, "dump"], env=env, capture_output=True, text=True, timeout=5
        )
        return done.stdout

    def check(self):
        self.start()

        def pictured():
            return self.running() and e2e.count(e2e.screenshot(), GREY) >= e2e.WINDOW

        e2e.until("the game's picture", pictured, 30)
        e2e.save(e2e.screenshot(), f"{self.keep}/gamescope.ppm")
        self.done("gamescope shows the game")
        # gamescope may ask only after its first picture.
        e2e.until("its window to be fullscreen", lambda: " fullscreen" in self.dump())
        self.done("its window is fullscreen")
        # The nested window needs the host's pointer on it, and a click.
        self.keys.click(960, 540)

        def locked():
            return self.running() and self.said("zwp_locked_pointer_v1") and self.said(".locked()")

        e2e.until("the pointer to be locked", locked)
        self.done("it locked the pointer")
        self.motions()
        mark = os.path.getsize(self.log)
        # A bind of xic's: no client keeps it, whatever it grabbed.
        self.keys.bind(e2e.H)
        e2e.until("the lock to be let go", lambda: self.said(".unlocked()", mark))
        self.done("a Mod bind freed the pointer")
        self.keys.bind(e2e.Q)
        e2e.until("gamescope to end", lambda: self.game.poll() is not None)
        self.done("Mod+Q closed it")
        if self.said("[error]"):
            raise e2e.Failed("xic logged an error")

    def motions(self):
        """Many small motions at once: every relative pointer hears each."""
        mark = os.path.getsize(self.log)
        for _ in range(MOTIONS):
            self.keys.send(self.keys.fake, POINTER_MOTION, struct.pack("ii", 256, 0))
        self.keys.roundtrip()
        pointers = set()

        def heard():
            with open(self.log, errors="replace") as log:
                log.seek(mark)
                text = log.read()
            # Whole lines only: xic may be writing the last one.
            whole = text[: text.rfind("\n") + 1].splitlines()
            lines = [l for l in whole if "-> " in l and ".relative_motion(" in l]
            pointers.update(l.split("-> ")[1].split(".")[0] for l in lines)
            return pointers and len(lines) >= MOTIONS * len(pointers)

        e2e.until(f"{MOTIONS} relative motions", lambda: self.running() and heard(), 10)
        self.done(f"each of {MOTIONS} relative motions reached {len(pointers)} pointers")

    def end(self):
        game = getattr(self, "game", None)
        if game and game.poll() is None:
            os.killpg(game.pid, signal.SIGTERM)
        super().end()


def main():
    xic, run, keep = sys.argv[1:4]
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
        os.environ["XIC_DEBUG"] = "protocol"
        session = Gamescope(xic, run, keep, "vulkan", keys)
        session.binary = xic
        session.check()
    except (e2e.Failed, OSError, subprocess.TimeoutExpired, GLib.Error) as error:
        failed = True
        print(f"e2e: FAIL gamescope: {error}", flush=True)
        try:
            e2e.save(e2e.screenshot(), f"{keep}/failed.ppm")
        except (e2e.Failed, OSError, GLib.Error):
            pass
    finally:
        if session:
            session.end()
        kwin.kill()
        kwin.wait(5)
    print(f"e2e: {'FAIL' if failed else 'PASS'}, logs in {keep}")
    sys.exit(1 if failed else 0)


main()
