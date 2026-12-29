#!/usr/bin/env python3
"""The driver of scripts/frame.sh; run through e2e.sh in its place."""

import json
import os
import signal
import struct
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import xlip  # noqa: E402

APPS = ["foot", "files", "music", "mail"]
# Where xic's window is on KWin's screen, and how large.
LEFT, TOP, WIDE, HIGH = 320, 154, 1280, 800
FULL, CURVED = 1, 5
RIGHT_BUTTON = 0x111
BAR = 36
# How much lighter or darker a pixel may be than the one before it, where
# nothing ends: less than any line is.
STEP = 24


def prepare(home):
    """A few apps for the dock."""
    apps = f"{home}/.local/share/applications"
    os.makedirs(apps, exist_ok=True)
    for app in APPS:
        with open(f"{apps}/{app}.desktop", "w") as out:
            out.write(f"[Desktop Entry]\nType=Application\nName={app}\nExec=foot\nIcon={app}\n")
    os.environ["XDG_DATA_HOME"] = f"{home}/.local/share"
    # A wallpaper that a seam would show on, frosted, and a line in the accent.
    wall = f"{home}/wall.png"
    waves = "geq=r='40+30*sin(X/190)':g='60+40*sin((X+Y)/260)':b='110+50*cos(Y/210)'"
    subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", f"color=s=1280x800,format=rgb24,{waves}", "-frames:v", "1", wall], check=True, timeout=20)
    state = f"{home}/.local/state/xiq"
    os.makedirs(state, exist_ok=True)
    theme = {"accent": "#e0a49cff", "background": "#000000b3", "bar_look": 3, "border_width": 3, "outline": 1, "frost_on_blur": True, "shadow": True, "text": "#e1e1e1ff"}
    for name, what in {"theme": theme, "wallpaper": {"current": wall, "dir": home, "auto": False, "match_colours": False}}.items():
        with open(f"{state}/{name}.json", "w") as out:
            json.dump(what, out)
    keep()


def keep(dock="left", look="Curved", style=CURVED, bar="top", scale=1.0, hide=0):
    """What the settings have of both."""
    state = f"{os.environ['HOME']}/.local/state/xiq"
    os.makedirs(state, exist_ok=True)
    size = {"height": BAR, "icons": 73, "width": None, "zoom": 100}
    bars = {"clock_mode": hide, "reserve": True, "style": style, "edge": bar, "size": dict(size, width=100)}
    docks = {"on": True, "edge": dock, "mode": "always", "look": look, "reserve": True, "size": size}
    pinned = [f"{app}.desktop" for app in APPS]
    files = {
        "bar": {"clock_mode": 0, "reserve": True, "monitors": {"nested": bars}},
        "dock": {"enabled": True, "launcher": True, "pinned": pinned, "monitors": {"nested": docks}},
        "scale": {"nested": scale},
    }
    for name, what in files.items():
        with open(f"{state}/{name}.json", "w") as out:
            json.dump(what, out)


class Frame(xlip.Xlip):
    def xiq(self):
        """The run's own xiq, which xic starts anew when it ends."""
        ours = f"XIC_E2E={os.environ['XIC_E2E']}".encode()
        for entry in os.listdir("/proc"):
            try:
                if entry.isdigit() and os.path.samefile(f"/proc/{entry}/exe", xlip.XIQ):
                    if ours in open(f"/proc/{entry}/environ", "rb").read().split(b"\0"):
                        return int(entry)
            except OSError:
                pass
        return None

    def looks(self, name, **settings):
        """A picture of the bar and the dock with these settings."""
        was = e2e.until("xiq", self.xiq)
        keep(**settings)
        os.kill(was, signal.SIGKILL)
        e2e.until("xiq to be back", lambda: self.xiq() not in (None, was))
        # (The dock has slid in by then.)
        time.sleep(1.8)
        return self.shot(name)

    def unbroken(self, shot, name, start, end):
        """Nothing ends on the way from `start` to `end`, on xic's window."""
        _, _, stride, data = shot
        (x, y), (x1, y1) = start, end
        steps = max(abs(x1 - x), abs(y1 - y))
        way = [(LEFT + x + (x1 - x) * k // steps, TOP + y + (y1 - y) * k // steps) for k in range(steps + 1)]
        seen = [tuple(data[py * stride + px * 4 : py * stride + px * 4 + 3]) for px, py in way]
        for at, one, other in zip(way, seen, seen[1:]):
            if max(abs(a - b) for a, b in zip(one, other)) > STEP:
                raise e2e.Failed(f"{name}: something ends at {at}: {one} beside {other}")

    def corner(self):
        """A dock at either end of the bar is one piece with it."""
        for look in ("Curved", "Full"):
            shot = self.looks(f"left-{look}", dock="left", look=look)
            self.unbroken(shot, f"left {look}", (8, 4), (8, 120))
            self.unbroken(shot, f"left {look}, across", (13, 4), (13, 120))
        shot = self.looks("right", dock="right")
        self.unbroken(shot, "right", (WIDE - 8, 4), (WIDE - 8, 120))
        self.looks("large", dock="left", scale=1.25)

    def under(self):
        """A dock at the bar's own edge is under it, as one piece with it."""
        for look in ("Curved", "Droplet"):
            shot = self.looks(f"top-{look}", dock="top", look=look)
            # (Between two of its icons.)
            across = WIDE // 2 - 17 if look == "Droplet" else 200
            self.unbroken(shot, f"top {look}", (across, BAR - 8), (across, BAR + 24))
        self.looks("top-floating", dock="top", style=2)

    def sides(self):
        """A bar at each of the other edges, with a dock at its end or its own
        edge."""
        shot = self.looks("bar-bottom", bar="bottom", dock="left")
        self.unbroken(shot, "bar at the bottom", (8, HIGH - 4), (8, HIGH - 120))
        shot = self.looks("bar-left", bar="left", dock="top")
        self.unbroken(shot, "bar at the left", (4, 8), (120, 8))
        shot = self.looks("bar-right", bar="right", dock="right")
        self.unbroken(shot, "bar at the right", (WIDE - BAR + 8, 200), (WIDE - BAR - 24, 200))
        self.looks("bar-left-floating", bar="left", dock="bottom", style=2)

    def panels(self):
        """What opens out of the bar comes out of its inner side."""
        for bar, icon, inside in (
            ("top", (924, 18), (924, 62)),
            ("bottom", (924, HIGH - 18), (924, HIGH - 62)),
            ("left", (18, 572), (200, 572)),
            ("right", (WIDE - 18, 572), (WIDE - 200, 572)),
        ):
            before = self.looks(f"shut-{bar}", bar=bar, dock="left" if bar in ("top", "bottom") else "bottom")
            self.point(icon)
            time.sleep(0.8)
            shot = self.shot(f"open-{bar}")
            self.point((WIDE // 2, HIGH // 2))
            if self.pixel(shot, inside) == self.pixel(before, inside):
                raise e2e.Failed(f"nothing opened out of the bar at the {bar}")
            time.sleep(1.4)

    def past(self):
        """What opens out of a bar with a dock at its own edge does so past that
        dock, which stays."""
        for bar, icon, dock, inside in (
            ("top", (924, 18), (13, BAR + 14), (924, 104)),
            ("bottom", (924, HIGH - 18), (13, HIGH - BAR - 14), (924, HIGH - 104)),
            ("left", (18, 572), (BAR + 14, 13), (200, 572)),
            ("right", (WIDE - 18, 572), (WIDE - BAR - 14, 13), (WIDE - 200, 572)),
        ):
            before = self.looks(f"dock-{bar}", bar=bar, dock=bar)
            self.point(icon)
            time.sleep(0.8)
            shot = self.shot(f"past-{bar}")
            self.point((WIDE // 2, HIGH // 2))
            if self.pixel(shot, dock) != self.pixel(before, dock):
                raise e2e.Failed(f"the dock at the {bar} went as a popup opened")
            if self.pixel(shot, inside) == self.pixel(before, inside):
                raise e2e.Failed(f"nothing opened past the dock at the {bar}")
            time.sleep(1.4)

    def menus(self):
        """The bar's menu and a notification are beside the bar, on the screen,
        with everything drawn larger too."""
        def at(v):
            return int(v * 1.25)

        for bar, spot, menu, card in (
            ("bottom", (500, HIGH - 18), (540, HIGH - at(BAR) - 40), (WIDE - 60, 30)),
            ("left", (18, 320), (at(BAR) + 60, 400), (WIDE - 60, 30)),
            ("right", (WIDE - 18, 320), (WIDE - at(BAR) - 60, 400), (WIDE - at(BAR) - 60, 30)),
        ):
            before = self.looks(f"large-{bar}", bar=bar, dock="bottom" if bar != "bottom" else "left", scale=1.25)
            self.press(spot, RIGHT_BUTTON)
            shot = self.shot(f"menu-{bar}")
            if self.pixel(shot, menu) == self.pixel(before, menu):
                raise e2e.Failed(f"no menu beside the bar at the {bar}")
            self.press((WIDE // 2, HIGH // 2))
            subprocess.run(["notify-send", "-t", "4000", "A message", "It is beside the bar."], check=True, timeout=5)
            time.sleep(1.2)
            shot = self.shot(f"told-{bar}")
            if self.pixel(shot, card) == self.pixel(before, card):
                raise e2e.Failed(f"no notification with the bar at the {bar}")

    def moves(self):
        """The bar goes to another edge as that is chosen, and opens there."""
        self.looks("before", bar="top", dock="top")
        # The bar's menu, its Settings, and there the page of the bar.
        for at, button in (((400, 18), RIGHT_BUTTON), ((436, 312), e2e.LEFT_BUTTON), ((223, 188), e2e.LEFT_BUTTON)):
            self.press(at, button)
        # The way across the bar's inner side, which its line and what is behind
        # it are on; and the sound's icon and a place in what opens there that the
        # settings' window leaves to be seen.
        ways = {
            "left": (972, (BAR - 8, 300), (BAR + 6, 300), (18, 572), (120, 572)),
            "right": (1044, (WIDE - BAR + 8, 300), (WIDE - BAR - 6, 300), (WIDE - 18, 572), (WIDE - 120, 572)),
            "bottom": (830, (400, HIGH - BAR + 8), (400, HIGH - BAR - 6), (924, HIGH - 18), (924, HIGH - BAR - 3)),
            "top": (902, None, None, (924, 18), None),
        }
        for edge, (choice, start, end, icon, inside) in ways.items():
            self.press((choice, 420))
            time.sleep(0.6)
            shot = self.shot(f"to-{edge}")
            if start:
                self.ends(shot, f"moved to the {edge}", start, end)
            self.point(icon)
            time.sleep(0.8)
            opened = self.shot(f"to-{edge}-open")
            if inside and self.pixel(opened, inside) == self.pixel(shot, inside):
                raise e2e.Failed(f"nothing opened out of the bar moved to the {edge}")

    def hides(self):
        """A bar that hides goes out of its own edge, and comes back there."""
        for bar, at, inside in (("left", (1, 400), (BAR - 8, 300)), ("bottom", (400, HIGH - 1), (400, HIGH - BAR + 8))):
            away = self.looks(f"away-{bar}", bar=bar, dock="right", hide=1)
            self.point(at)
            time.sleep(0.9)
            back = self.shot(f"back-{bar}")
            if self.pixel(back, inside) == self.pixel(away, inside):
                raise e2e.Failed(f"a hidden bar at the {bar} did not come out")
            self.point((WIDE // 2, HIGH // 2))
            time.sleep(1.6)
            if self.pixel(self.shot(f"gone-{bar}"), inside) != self.pixel(away, inside):
                raise e2e.Failed(f"a bar at the {bar} did not hide again")

    def ends(self, shot, name, start, end):
        """Something does end on that way: the bar is there."""
        try:
            self.unbroken(shot, name, start, end)
        except e2e.Failed:
            return
        raise e2e.Failed(f"{name}: no bar between {start} and {end}")

    def press(self, at, button=e2e.LEFT_BUTTON):
        self.point(at)
        time.sleep(0.1)
        for down in (1, 0):
            self.keys.send(self.keys.fake, 2, struct.pack("II", button, down))
        self.keys.roundtrip()
        time.sleep(0.7)

    def point(self, at):
        x, y = at
        self.keys.send(self.keys.fake, 9, struct.pack("ii", (LEFT + x) * 256, (TOP + y) * 256))
        self.keys.roundtrip()

    @staticmethod
    def pixel(shot, at):
        _, _, stride, data = shot
        start = (TOP + at[1]) * stride + (LEFT + at[0]) * 4
        return tuple(data[start : start + 3])


if __name__ == "__main__":
    xlip.drive("frame", Frame, ["corner", "under", "sides", "panels", "past", "menus", "moves", "hides"], prepare)
