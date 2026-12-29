#!/usr/bin/env python3
"""The driver of scripts/frame.sh; run through e2e.sh in its place."""

import json
import os
import signal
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


def keep(dock="left", look="Curved", style=CURVED, bar="top", scale=1.0):
    """What the settings have of both."""
    state = f"{os.environ['HOME']}/.local/state/xiq"
    os.makedirs(state, exist_ok=True)
    size = {"height": BAR, "icons": 73, "width": None, "zoom": 100}
    bars = {"clock_mode": 0, "reserve": True, "style": style, "edge": bar, "size": dict(size, width=100)}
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


if __name__ == "__main__":
    xlip.drive("frame", Frame, ["corner", "under"], prepare)
