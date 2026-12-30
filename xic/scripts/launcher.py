#!/usr/bin/env python3
"""The driver of scripts/launcher.sh; run through e2e.sh in its place."""

import json
import os
import struct
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import xlip  # noqa: E402

CTRL, SHIFT, D, DOWN, S = 29, 42, 32, 108, 31
e2e.KEYS.update(s=S)
RIGHT_BUTTON = 0x111
# The middle of xic's window on KWin's screen, where the launcher is, and how
# far from it the launcher's left edge is; a place in it where nothing is drawn.
MIDDLE, HALF = (960, 554), 320
EMPTY = (MIDDLE[0] - HALF + 8, MIDDLE[1])
# Its icon to restart with, as the pictures show it.
RESTART = (738, 857)


def prepare(home):
    """It has the power icons."""
    state = f"{home}/.local/state/xiq"
    os.makedirs(state, exist_ok=True)
    with open(f"{state}/panels.json", "w") as out:
        json.dump({"power": True}, out)


class User(xlip.Xlip):
    def pins(self):
        try:
            with open(f"{os.environ['XDG_STATE_HOME']}/xiq/launcher-pins.json") as kept:
                return json.load(kept)
        except FileNotFoundError:
            return []

    def pixel(self, shot, at):
        return bytes(shot[3][at[1] * shot[2] + at[0] * 4 :][:3])

    def pin(self):
        self.keys.key(CTRL, 1)
        self.keys.key(SHIFT, 1)
        self.keys.tap(D)
        self.keys.key(SHIFT, 0)
        self.keys.key(CTRL, 0)

    def pinned(self):
        """It grows by the shelf at once: no picture is without it."""
        self.ask("launcher", "open")
        time.sleep(1)
        ground = self.pixel(self.shot("open"), EMPTY)
        for n in (1, 2):
            self.keys.tap(DOWN)
            self.keys.tap(DOWN)
            self.pin()
            shots = [e2e.screenshot() for _ in range(12)]
            for k, shot in enumerate(shots):
                if self.pixel(shot, EMPTY) != ground:
                    e2e.save(shot, f"{self.keep}/gone-{n}-{k}.ppm")
                    raise e2e.Failed(f"picture {k} after pinning is without the launcher")
            e2e.save(shots[0], f"{self.keep}/pinned-{n}-first.ppm")
            time.sleep(0.4)
            self.shot(f"pinned-{n}")
            if len(self.pins()) != n:
                raise e2e.Failed(f"pinned are {self.pins()}")
        self.session.done("two apps were pinned by key while it was open")

    def menu(self):
        self.move((MIDDLE[0], MIDDLE[1] + 40))
        for down in (1, 0):
            self.keys.send(self.keys.fake, 2, struct.pack("II", RIGHT_BUTTON, down))
            self.keys.roundtrip()
        time.sleep(0.6)
        self.shot("menu")
        self.keys.tap(xlip.ESCAPE)
        time.sleep(0.4)
        self.shot("menu-closed")
        self.session.done("an app's menu opened, and Escape closed it")

    def searched(self):
        self.keys.type("s")
        time.sleep(0.6)
        self.shot("typed")
        self.session.done("something was typed")

    def power(self):
        """Pointed at, never clicked: a restart would be of the whole computer."""
        self.move(RESTART)
        self.shot("power")
        self.keys.tap(xlip.ESCAPE)
        self.keys.tap(xlip.ESCAPE)
        time.sleep(0.8)
        self.shot("closed")
        self.session.done("the power icons were pointed at")


if __name__ == "__main__":
    xlip.drive("launcher", User, ["pinned", "menu", "searched", "power"], prepare)
