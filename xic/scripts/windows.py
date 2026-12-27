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

ALT, TAB, F, L = 56, 15, 33, 38
UP, LEFT, RIGHT, DOWN = 103, 105, 106, 108
FIRST, SECOND = e2e.COLOURS["foot"], (0x20, 0x70, 0x40)
# xic's window on KWin's screen: left, top, right, bottom.
SCREEN = (320, 154, 1600, 954)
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
        shell = ["foot", f"--override=colors-dark.background={shade}", "--title=The second one", "sleep", "120"]
        self.other = subprocess.Popen(shell, env=self.env, stderr=subprocess.DEVNULL)
        e2e.until("the second terminal", lambda: found(e2e.screenshot(), SECOND))

    def usual(self):
        """What xiq is like where nothing was chosen yet: the bar and the dock,
        as high as each other, keep windows clear of them, the launcher is in
        the middle."""
        self.second()
        _, top, _, bottom = self.there(SECOND)
        self.shot("usual")
        above, below = top - SCREEN[1], SCREEN[3] - bottom
        self.expect(f"windows begin {above} below the top and end {below} above the bottom", above > 40 and abs(above - below) <= 2)
        # The machine's popup, for a look. Never a click there: its power icons
        # would be those of the whole computer.
        self.point(SCREEN[2] - 22, SCREEN[1] + 22)
        time.sleep(0.8)
        self.shot("machine")
        self.point(SCREEN[0] + 40, SCREEN[1] + 300)
        time.sleep(0.8)
        self.ask("launcher", "open")
        time.sleep(0.8)
        self.shot("launcher")
        self.keys.tap(xlip.ESCAPE)
        time.sleep(0.5)
        self.session.done("windows are clear of the bar and the dock")

    def titlebars(self):
        """They come over open windows, which are that much lower."""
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

    def fullscreen(self):
        """Mod+Shift+F leaves nothing of the monitor to the bar, and brings it
        back."""
        was = self.there(SECOND)
        for on in (True, False):
            self.keys.key(e2e.SHIFT, 1)
            self.keys.bind(F)
            self.keys.key(e2e.SHIFT, 0)
            time.sleep(0.6)
            now = self.there(SECOND)
            if on:
                self.shot("fullscreen")
                self.expect(f"it is at {now}, not over all of it", now == SCREEN)
        self.expect(f"it went from {was} to {now}", now == was)
        self.session.done("a fullscreen window has no bar, and has it again after")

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

    def docked(self):
        """One that is minimized is under its app's icon, the only one there is,
        which brings it back."""
        middle = (SCREEN[0] + SCREEN[2]) // 2
        # The dock is in the middle, and its icons so far from its edge.
        row = SCREEN[3] - 22
        self.point(SCREEN[0] + 40, SCREEN[1] + 300)
        time.sleep(0.6)
        self.shot("dock")
        self.point(middle, row)
        time.sleep(1)
        self.shot("previews")
        self.point(SCREEN[0] + 40, SCREEN[1] + 300)
        time.sleep(1)
        self.keys.click(*self.bar(SECOND, MINIMIZE))
        time.sleep(0.8)
        self.expect("it is still there", self.rest(SECOND) is None)
        self.shot("dock-minimized")
        self.point(middle, row)
        time.sleep(1)
        self.shot("preview-minimized")
        # Its app has the focus, by the other window: on to what is minimized.
        self.keys.click(middle, row)
        time.sleep(0.6)
        self.there(SECOND)
        self.session.done("a minimized window came back from its app's icon in the dock")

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
        self.drag(self.bar(SECOND), ((SCREEN[0] + SCREEN[2]) // 2 - 200, SCREEN[1]))
        time.sleep(0.6)
        now = self.there(SECOND)
        self.shot("at-the-top")
        self.expect(f"it is at {now}, not maximized", now[2] - now[0] > (SCREEN[2] - SCREEN[0]) * 9 // 10)
        self.keys.click(*self.bar(SECOND, MAXIMIZE))
        self.rest(SECOND)
        self.session.done("one dragged to the top was maximized")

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

    def placed(self):
        """Maximized, one is dragged off again by its bar, at its own size; the
        arrows have it on a half and all of the screen."""
        left, top, right, bottom = self.there(SECOND)
        own = right - left
        self.keys.click(*self.bar(SECOND, MAXIMIZE))
        time.sleep(0.5)
        whole = self.there(SECOND)
        self.expect("it is not maximized", whole[2] - whole[0] > (SCREEN[2] - SCREEN[0]) * 9 // 10)
        x, y = self.bar(SECOND)
        self.drag((x, y), (x + 200, y + 200), hold=0)
        time.sleep(0.4)
        loose = self.there(SECOND)
        self.expect(f"it is at {loose}, not {own} wide", abs(loose[2] - loose[0] - own) <= 3 and loose[1] > whole[1] + 100)
        self.session.done("a maximized window was dragged off by its bar")
        middle = (SCREEN[0] + SCREEN[2]) // 2
        for key, there in ((LEFT, lambda at: at[2] <= middle), (RIGHT, lambda at: at[0] >= middle), (UP, lambda at: at[2] - at[0] > 1000), (DOWN, lambda at: at == loose)):
            self.keys.bind(key)
            time.sleep(0.4)
            at = self.there(SECOND)
            self.expect(f"arrow {key} put it at {at}", there(at))
        self.session.done("the arrows placed it")

    def resized(self):
        """By the border at its left, which is just beside it: at its right is
        the other one, which floats too by now."""
        left, top, right, bottom = self.there(SECOND)
        at = (left - 5, (top + bottom) // 2)
        self.point(*at)
        self.shot("border")
        self.drag(at, (at[0] - 80, at[1]), hold=0)
        time.sleep(0.4)
        now = self.there(SECOND)
        self.expect(f"it went from {(left, right)} to {(now[0], now[2])}", abs(now[2] - right) <= 12 and abs(now[0] - left + 80) <= 12)
        self.session.done("a window was resized by its border")

    def tiled(self):
        """The bar's icon turns this workspace, whose floats are tiled."""
        self.set("new-windows", "tile")
        time.sleep(0.6)
        first, second = self.there(FIRST), self.there(SECOND)
        self.expect(f"they are at {first} and {second}", first[1] == second[1] and first[3] == second[3])
        self.shot("tiled-again")
        self.session.done("a workspace turned to tiles had its floats tiled")

    def stacked(self):
        """A stack with nothing beside it has all of the width; Super+Shift+L
        takes only the window with the focus out of it."""
        with_alt = lambda: (self.keys.key(ALT, 1), self.keys.bind(e2e.H), self.keys.key(ALT, 0))
        with_alt()
        time.sleep(0.6)
        self.shot("stacked")
        first, second = self.there(FIRST), self.there(SECOND)
        self.expect(f"they are at {first} and {second}, no stack", first[0] == second[0] and first[2] == second[2] and first[1] != second[1])
        wide = second[2] - second[0]
        self.expect(f"the stack is {wide} wide", wide > (SCREEN[2] - SCREEN[0]) * 9 // 10)
        self.session.done("a stack alone was as wide as the screen")
        self.keys.key(e2e.SHIFT, 1)
        self.keys.bind(L)
        self.keys.key(e2e.SHIFT, 0)
        time.sleep(0.6)
        self.shot("moved-aside")
        first, second = self.there(FIRST), self.there(SECOND)
        self.expect(f"they are at {first} and {second}, not beside each other", first[2] < second[0] and first[1] == second[1])
        self.session.done("only the focused window was moved out of it")

    def turned(self):
        """The workspace turns to floats: its tiles stay where they are, as
        large but for what a floating terminal takes off to have whole letters,
        and can be resized by their borders."""
        was = [self.there(colour) for colour in (FIRST, SECOND)]
        self.set("new-windows", "float")
        time.sleep(0.6)
        self.shot("turned")
        now = [self.there(colour) for colour in (FIRST, SECOND)]
        for (left, top, right, bottom), at in zip(was, now):
            letters = 0 <= right - at[2] < 16 and 0 <= bottom - at[3] < 32
            self.expect(f"they went from {was} to {now}", at[:2] == (left, top) and letters)
        left, top, right, bottom = now[1]
        at = ((left + right) // 2, bottom + 5)
        self.drag(at, (at[0], at[1] - 120), hold=0)
        time.sleep(0.4)
        second = self.there(SECOND)
        self.expect(f"it went from {now[1]} to {second}", second[:2] == (left, top) and abs(bottom - 120 - second[3]) <= 32)
        # (But for the shadow that falls on its edge.)
        first = self.there(FIRST)
        self.expect(f"the other one went from {now[0]} to {first}", all(abs(a - b) <= 8 for a, b in zip(first, now[0])))
        self.shot("turned-resized")
        self.set("new-windows", "tile")
        time.sleep(0.6)
        self.session.done("tiles floated where they were, and were resized by the border")

    def launched(self):
        """Super alone, as it is from the start, and xic's mark on the bar."""
        before = e2e.screenshot()
        self.keys.tap(e2e.LOGO)
        time.sleep(0.8)
        self.shot("super-alone")
        self.expect("nothing opened", self.middle(before) != self.middle(e2e.screenshot()))
        self.keys.tap(e2e.LOGO)
        time.sleep(0.8)
        self.expect("it did not close", self.middle(before) == self.middle(e2e.screenshot()))
        self.session.done("Super alone opened the launcher, and closed it")

    def middle(self, shot):
        """Some rows of the picture where the launcher comes to be."""
        width, height, stride, data = shot
        row = (SCREEN[1] + SCREEN[3]) // 2 - 60
        return [data[y * stride + 850 * 4 : y * stride + 1070 * 4] for y in range(row, row + 4)]

    def closed(self):
        self.keys.click(*self.bar(SECOND, CLOSE))
        e2e.until("the window to close", lambda: found(e2e.screenshot(), SECOND) is None, 5)
        self.other.wait(5)
        self.session.done("a button closed one")


if __name__ == "__main__":
    parts = ["usual", "titlebars", "maximized", "fullscreen", "minimized", "dragged", "floating", "placed", "resized", "docked", "tiled", "stacked", "turned", "launched", "closed"]
    xlip.drive("windows", User, parts, lambda home: None)
