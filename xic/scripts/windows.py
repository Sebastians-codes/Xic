#!/usr/bin/env python3
"""The driver of scripts/windows.sh; run through e2e.sh in its place."""

import os
import struct
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import xlip  # noqa: E402

ALT, TAB = 56, 15
FIRST, SECOND = e2e.COLOURS["foot"], (0x20, 0x70, 0x40)
# The titlebar's height, and how far from its end the middle of each button is.
BAR, CLOSE, MAXIMIZE, MINIMIZE = 32, 22, 54, 86


def found(shot, colour):
    """The rectangle of a terminal of about this colour: left, top, right,
    bottom."""
    width, height, stride, data = shot
    near = [bytes(abs(v - of) < 12 for v in range(256)) for of in colour]
    left, top, right, bottom = width, None, 0, 0
    # A run of it: letters are of other colours, and so are round corners.
    run = b"\1" * 40
    for y in range(height):
        row = data[y * stride : y * stride + width * 4]
        parts = [int.from_bytes(row[c::4].translate(near[c]), "big") for c in range(3)]
        there = (parts[0] & parts[1] & parts[2]).to_bytes(width, "big")
        first = there.find(run)
        if first < 0:
            continue
        top = y if top is None else top
        left, right, bottom = min(left, first), max(right, there.rfind(run) + len(run)), y + 1
    return None if top is None else (left, top, right, bottom)


class User(xlip.Xlip):
    def set(self, name, value):
        subprocess.run([self.xic, "set", name, value], env=self.env, check=True, timeout=5)

    def rest(self, colour):
        """Where a terminal is once it moves no more, or that it is nowhere."""
        was = found(e2e.screenshot(), colour)
        for _ in range(20):
            time.sleep(0.15)
            now = found(e2e.screenshot(), colour)
            if now == was:
                return now
            was = now
        raise e2e.Failed("a window does not come to rest")

    def there(self, colour):
        at = self.rest(colour)
        if at is None:
            raise e2e.Failed(f"no window of {colour}")
        return at

    def bar(self, colour, back=None):
        """A point of a window's bar: that far from its end, or in its title."""
        left, top, right, _ = self.there(colour)
        return (right - back if back else left + 60, top - BAR // 2)

    def point(self, x, y):
        self.keys.send(self.keys.fake, 9, struct.pack("ii", int(x) * 256, int(y) * 256))
        self.keys.roundtrip()
        time.sleep(0.15)

    def expect(self, what, true):
        if not true:
            raise e2e.Failed(what)

    def second(self):
        shade = "%02x%02x%02x" % SECOND
        shell = ["foot", f"--override=colors-dark.background={shade}", "--title=The second one", "sleep", "60"]
        self.other = subprocess.Popen(shell, env=self.env, stderr=subprocess.DEVNULL)
        e2e.until("the second terminal", lambda: found(e2e.screenshot(), SECOND))

    def titlebars(self):
        """They come over open windows, which are that much lower."""
        self.second()
        _, was, *_ = self.there(SECOND)
        # A border one can see, which goes around the bar as well.
        self.set("client-ring-width", "3")
        self.set("titlebars", "on")
        time.sleep(0.5)
        _, top, *_ = self.there(SECOND)
        self.expect(f"the terminal went from {was} to {top}", abs(top - was - BAR) <= 1)
        self.shot("titlebars")
        self.point(*self.bar(SECOND, CLOSE))
        self.shot("close-lit")
        self.point(*self.bar(SECOND, MINIMIZE))
        self.shot("minimize-lit")
        self.session.done("open windows were given titlebars")

    def maximized(self):
        left, _, right, _ = self.there(SECOND)
        self.keys.click(*self.bar(SECOND, MAXIMIZE))
        time.sleep(0.5)
        now = self.there(SECOND)
        self.expect("it is not wider", now[2] - now[0] > (right - left) * 3 // 2)
        self.shot("maximized")
        # And back, by a double click on the title.
        self.keys.click(*self.bar(SECOND))
        self.keys.click(*self.bar(SECOND))
        time.sleep(0.5)
        now = self.there(SECOND)
        self.expect("it is not as wide as it was", abs(now[2] - now[0] - (right - left)) <= 2)
        self.session.done("a button maximized one, a double click gave it back its size")

    def minimized(self):
        self.keys.click(*self.bar(SECOND, MINIMIZE))
        time.sleep(0.5)
        self.expect("it is still there", self.rest(SECOND) is None)
        self.shot("minimized")
        self.keys.key(ALT, 1)
        self.keys.tap(TAB)
        time.sleep(0.6)
        self.shot("cards")
        self.keys.key(ALT, 0)
        time.sleep(0.5)
        self.there(SECOND)
        self.session.done("a button minimized one, Alt+Tab brought it back")

    def dragged(self):
        """To the left side, which gives it that half, and to the top."""
        left, top, right, bottom = self.there(SECOND)
        start = self.bar(SECOND)
        edge = min(left, self.there(FIRST)[0]) - 4
        self.drag(start, (edge, (top + bottom) // 2))
        time.sleep(0.5)
        now = self.there(SECOND)
        self.shot("at-the-side")
        self.expect(f"it is at {now}, not at the left", now[0] < edge + 40 and now[0] < self.there(FIRST)[0])
        self.session.done("a window dragged to a side took that half")

    def floating(self):
        """New windows float, and are carried about by their bars."""
        self.set("new-windows", "float")
        self.other.kill()
        e2e.until("it to be gone", lambda: found(e2e.screenshot(), SECOND) is None)
        self.second()
        left, top, right, bottom = self.there(SECOND)
        self.shot("floating")
        self.drag(self.bar(SECOND), (left + 160, top + 60), hold=0)
        time.sleep(0.4)
        now = self.there(SECOND)
        self.expect(f"it went from {(left, top)} to {now[:2]}", abs(now[0] - left - 100) <= 3 and abs(now[1] - top - 76) <= 3)
        self.expect("it is of another size", (now[2] - now[0], now[3] - now[1]) == (right - left, bottom - top))
        self.session.done("a new window floated and was carried by its bar")

    def closed(self):
        self.keys.click(*self.bar(SECOND, CLOSE))
        e2e.until("the window to close", lambda: found(e2e.screenshot(), SECOND) is None, 5)
        self.other.wait(5)
        self.session.done("a button closed one")


if __name__ == "__main__":
    parts = ["titlebars", "maximized", "minimized", "dragged", "floating", "closed"]
    xlip.drive("windows", User, parts, lambda home: None)
