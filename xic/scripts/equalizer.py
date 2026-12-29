#!/usr/bin/env python3
"""The driver of scripts/equalizer.sh; run through e2e.sh in its place."""

import cmath
import json
import math
import os
import struct
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import xlip  # noqa: E402
import xsboard  # noqa: E402

RATE = 48000
e2e.KEYS.update(n=49, i=23, g=34, h=35)
# What is played, in Hz: each is as loud as the other.
LOW, HIGH = 60, 1000

SERVER = """context.modules = [
  { name = libpipewire-module-pipe-tunnel args = { tunnel.mode = sink
    pipe.filename = "%s" audio.format = S16LE audio.rate = 48000
    audio.channels = 1 audio.position = [ MONO ]
    stream.props = { node.name = "speakers" node.description = "Speakers"
      media.class = Audio/Sink priority.session = 2000 } } }
]
context.objects = [
  { factory = adapter args = { factory.name = support.null-audio-sink
    node.name = "headset" node.description = "Headset"
    media.class = "Audio/Sink" audio.position = [ FL FR ] object.linger = true } }
]
"""


def prepare(home):
    """A sound that is played all along, and the sound server, in the run's
    folders. The tools that ask it are the real ones: they find no other."""
    run, keep, runtime = sys.argv[2], sys.argv[3], os.environ["XDG_RUNTIME_DIR"]
    for tool in ("pactl", "wpctl"):
        os.remove(f"{run}/bin/{tool}")
    make = ["ffmpeg", "-loglevel", "error"]
    for hertz in (LOW, HIGH):
        make += ["-f", "lavfi", "-i", f"sine=f={hertz}:d=80:r={RATE}"]
    make += ["-filter_complex", "amix=inputs=2:normalize=0,volume=1.5", f"{home}/tones.flac"]
    subprocess.run(make, check=True, timeout=20)
    config = os.environ["XDG_CONFIG_HOME"]
    fifo = f"{runtime}/speakers"
    os.mkfifo(fifo, 0o600)
    with open(f"{keep}/speakers.raw", "wb") as out:
        heard = subprocess.Popen(["cat", fifo], stdout=out)
    for path, text in [("pipewire/pipewire.conf.d", SERVER % fifo), ("wireplumber/wireplumber.conf.d", xsboard.MANAGER)]:
        os.makedirs(f"{config}/{path}")
        with open(f"{config}/{path}/10-run.conf", "w") as out:
            out.write(text)
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    server = subprocess.Popen(["pipewire"], **quiet)
    e2e.until("the sound server", lambda: os.path.exists(f"{runtime}/pipewire-0"))
    ends = [heard, server, subprocess.Popen(["wireplumber"], **quiet), subprocess.Popen(["pipewire-pulse"], **quiet)]
    e2e.until("its other socket", lambda: os.path.exists(f"{runtime}/pulse/native"))
    e2e.until("the speakers", lambda: b"speakers" in subprocess.run(["pactl", "get-default-sink"], capture_output=True).stdout)
    ends.append(subprocess.Popen(["pw-cat", "--playback", f"{home}/tones.flac"], **quiet))
    return ends


# The bar's icon on KWin's screen, and where the popup's body begins, as the
# pictures show it; then what is in the popup, from there on.
SOUND = (1245, 176)
POPUP = (1055, 198)
SWITCH, EDIT, NEW = (119, 177), (295, 177), (343, 177)
FIRST, OTHERS = (56, 317), (70, 433)
# The first of the curves, "Harman": the bands of it that do something.
HARMAN = [{"hz": 105, "db": 6.4, "q": 0.7}, {"hz": 1000, "db": 0, "q": 1}, {"hz": 2500, "db": -1.4, "q": 0.7}]
# With a curve that is changed: its name, the middle of its graph, and what
# ends it.
NAME, DONE = (120, 62), (336, 62)
GRAPH, WIDE, HIGH_DB = (24, 190), 332, 104 / 15


def louder(bands, hertz):
    """What the kept bands do to a tone, in dB, by the cookbook's formulas."""
    whole = 0
    for index, band in enumerate(bands):
        a, w = 10 ** (band["db"] / 40), 2 * math.pi * band["hz"] / RATE
        cos, alpha = math.cos(w), math.sin(w) / (2 * band["q"])
        if index in (0, len(bands) - 1):
            side = 1 if index == 0 else -1
            cos, s = cos * side, 2 * math.sqrt(a) * alpha
            over = [a * (a + 1 - (a - 1) * cos + s), side * 2 * a * (a - 1 - (a + 1) * cos), a * (a + 1 - (a - 1) * cos - s)]
            under = [a + 1 + (a - 1) * cos + s, side * -2 * (a - 1 + (a + 1) * cos), a + 1 + (a - 1) * cos - s]
        else:
            over = [1 + alpha * a, -2 * cos, 1 - alpha * a]
            under = [1 + alpha / a, -2 * cos, 1 - alpha / a]
        z = cmath.exp(-2j * math.pi * hertz / RATE)
        whole += 20 * math.log10(abs(sum(c * z**n for n, c in enumerate(over)) / sum(c * z**n for n, c in enumerate(under))))
    return whole


def played(bands):
    """Both tones, with all of it quieter for music to be as loud as before: by
    how loud each octave of it is, and ITU-R BS.1770's weights."""
    head = [1.53512485958697, -2.69169618940638, 1.19839281085285], [1, -1.69065929318241, 0.73248077421585]
    low = [1, -2, 1], [1, -1.99004745483398, 0.99007225036621]
    whole = played = 0
    for hertz in (20 * 1000 ** (n / 127) for n in range(128)):
        z = cmath.exp(-2j * math.pi * hertz / RATE)
        ear = [abs(sum(c * z**n for n, c in enumerate(over)) / sum(c * z**n for n, c in enumerate(under))) for over, under in (head, low)]
        octaves = math.log2(hertz / 60)
        weight = 10 ** (-2 * abs(octaves) * (3 if octaves < 0 else 1) / 10) * (ear[0] * ear[1]) ** 2
        whole, played = whole + weight, played + weight * 10 ** (louder(bands, hertz) / 10)
    quieter = max(0, 10 * math.log10(played / whole))
    return louder(bands, LOW) - quieter, louder(bands, HIGH) - quieter


class User(xlip.Xlip):
    def levels(self):
        """How loud each tone comes out of the speakers, in dB."""
        time.sleep(1.2)
        with open(f"{self.keep}/speakers.raw", "rb") as heard:
            heard.seek(-RATE, os.SEEK_END)
            data = heard.read(RATE)
        samples = struct.unpack(f"<{RATE // 2}h", data)
        found = []
        for hertz in (LOW, HIGH):
            turn = 2 * math.pi * hertz / RATE
            a = sum(s * math.cos(turn * n) for n, s in enumerate(samples))
            b = sum(s * math.sin(turn * n) for n, s in enumerate(samples))
            found.append(20 * math.log10(2 * math.hypot(a, b) / len(samples) / 32768 + 1e-9))
        return found

    def expect(self, what, low, high):
        """Both are that much louder than at first, to a tenth of a dB."""
        now = [a - b for a, b in zip(self.levels(), self.first)]
        print(f"      {what}: {now[0]:+.2f} dB at {LOW} Hz, {now[1]:+.2f} dB at {HIGH} Hz")
        if abs(now[0] - low) > 0.1 or abs(now[1] - high) > 0.1:
            raise e2e.Failed(f"{what}: {now} dB is not {low}, {high}")

    def kept(self):
        with open(f"{os.environ['XDG_STATE_HOME']}/xiq/eq.json") as kept:
            return json.load(kept)

    def at(self, place):
        return POPUP[0] + place[0], POPUP[1] + place[1]

    def press(self, place):
        self.click(self.at(place))
        time.sleep(0.4)

    def opens(self):
        self.first = self.levels()
        self.move((SOUND[0] - 300, 400))
        self.move(SOUND)
        time.sleep(0.6)
        self.click(SOUND)
        time.sleep(0.8)
        self.shot("popup")
        self.expect("with none", 0, 0)
        self.session.done("the sound popup is open, and changes nothing")

    def picks(self):
        """A curve of those that come with xiq, and none again."""
        self.press(FIRST)
        self.expect("Harman", *played(HARMAN))
        self.shot("harman")
        self.press(OTHERS)
        self.shot("others")
        self.press(OTHERS)
        self.press(SWITCH)
        self.expect("turned off", 0, 0)
        self.session.done("a curve that is picked is heard, and turned off again")

    def draws(self):
        """One of the user's own: pulled at, named, and remembered."""
        self.press(NEW)
        time.sleep(0.4)
        self.shot("new")
        x = GRAPH[0] + WIDE * math.log(1300 / 20) / math.log(1000)
        fake, button = self.keys.fake, struct.pack("II", e2e.LEFT_BUTTON, 1)
        self.move(self.at((x, GRAPH[1])))
        self.keys.send(fake, 2, button)
        for step in range(1, 25):
            self.keys.send(fake, 9, struct.pack("ii", *(int(v * 256) for v in self.at((x - step, GRAPH[1] - step * 2.6)))))
            self.keys.roundtrip()
            time.sleep(0.016)
        self.shot("pulled")
        self.keys.send(fake, 2, struct.pack("II", e2e.LEFT_BUTTON, 0))
        self.keys.roundtrip()
        time.sleep(0.3)
        [curve] = self.kept()["curves"]
        if not 8 < curve["bands"][4]["db"] < 10:
            raise e2e.Failed(f"the band did not follow: {curve}")
        self.expect("drawn", *played(curve["bands"]))
        self.press(NAME)
        self.keys.type("night")
        self.keys.tap(e2e.ENTER)
        time.sleep(0.3)
        self.shot("named")
        self.press(DONE)
        time.sleep(0.6)
        self.shot("done")
        name, played_by = self.kept()["curves"][0]["name"], self.kept()["outputs"]["speakers"]
        if name != "night" or not played_by["on"]:
            raise e2e.Failed(f"it is not remembered: {self.kept()}")
        self.expect("done", *played(curve["bands"]))
        self.session.done("a curve is drawn, heard as it is drawn, and remembered")


if __name__ == "__main__":
    xlip.drive("equalizer", User, ["opens", "picks", "draws"], prepare)
