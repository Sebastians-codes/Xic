#!/usr/bin/env python3
"""The driver of scripts/xsboard.sh; run through e2e.sh in its place."""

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

RATE = 48000
NUM0, NUM1, NUM2, F9 = 82, 79, 80, 67
A, I, K, ESCAPE = 30, 23, 37, 1
# What the two sounds are, in Hz, and what a clip begins and ends with.
HORN, DRUM = 880, 1500
BEFORE, AFTER = 330, 2200

SERVER = """context.objects = [
  { factory = adapter args = { factory.name = support.null-audio-sink
    node.name = "speakers" node.description = "Speakers"
    media.class = "Audio/Sink" audio.position = [ FL FR ] object.linger = true } }
  { factory = adapter args = { factory.name = support.null-audio-sink
    node.name = "mic" node.description = "Microphone"
    media.class = "Audio/Source/Virtual" audio.position = [ MONO ] object.linger = true } }
]
"""
MANAGER = """wireplumber.profiles = { main = {
  hardware.audio = disabled
  hardware.bluetooth = disabled
  hardware.video-capture = disabled
  support.reserve-device = disabled
  support.portal-permissionstore = disabled
  support.logind = disabled
  monitor.bluez.seat-monitoring = disabled
} }
"""


def prepare(home):
    """Two sounds of the user's, and the sound server, in the run's folders."""
    os.makedirs(f"{home}/Music")
    # The last one written is the first that is offered.
    for name, hertz, seconds in [("Drum", DRUM, 6), ("Horn", HORN, 3)]:
        path = f"{home}/Music/{name}.flac"
        make = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", f"sine=f={hertz}:d={seconds}:r=44100"]
        subprocess.run([*make, "-ac", "2", path], check=True, timeout=20)
        now = time.time() - (100 if name == "Drum" else 50)
        os.utime(path, (now, now))
    os.makedirs(f"{home}/Videos/Clips")
    clip = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=60:d=6"]
    for hertz in (BEFORE, AFTER):
        clip += ["-f", "lavfi", "-i", f"sine=f={hertz}:d=3:r=48000"]
    clip += ["-filter_complex", "[1:a][2:a]concat=n=2:v=0:a=1[a]", "-map", "0:v", "-map", "[a]"]
    path = f"{home}/Videos/Clips/Overwatch 2026-12-20 21-00-16.mp4"
    subprocess.run([*clip, "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac", path], check=True, timeout=30)
    os.utime(path, (time.time() - 200, time.time() - 200))
    config, runtime = os.environ["XDG_CONFIG_HOME"], os.environ["XDG_RUNTIME_DIR"]
    for path, text in [("pipewire/pipewire.conf.d", SERVER), ("wireplumber/wireplumber.conf.d", MANAGER)]:
        os.makedirs(f"{config}/{path}")
        with open(f"{config}/{path}/10-run.conf", "w") as out:
            out.write(text)
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    server = subprocess.Popen(["pipewire"], **quiet)
    e2e.until("the sound server", lambda: os.path.exists(f"{runtime}/pipewire-0"))
    return [server, subprocess.Popen(["wireplumber"], **quiet)]


class Ear:
    """A program that records: the microphone, or what the speakers play."""

    def __init__(self, keep, name, speakers=False):
        self.name, self.path = name, f"{keep}/{name}.raw"
        self.out = open(self.path, "wb")
        props = f'{{ node.name = "{name}" application.name = "{name}" stream.capture.sink = {str(speakers).lower()} }}'
        record = ["pw-cat", "--record", "--raw", "--format", "s16", "--rate", str(RATE), "--channels", "1", "-P", props, "-"]
        self.program = subprocess.Popen(record, stdout=self.out, stderr=subprocess.DEVNULL)

    def leave(self):
        self.program.kill()
        self.program.wait(5)

    def samples(self, since):
        with open(self.path, "rb") as heard:
            data = heard.read()[since * 2 :]
        return struct.unpack(f"<{len(data) // 2}h", data[: len(data) // 2 * 2])

    def now(self):
        return os.path.getsize(self.path) // 2

    def hears(self, hertz, since=None):
        """How strong a tone is in the last tenth of a second, or in each
        since then, of 1."""
        samples = self.samples(self.now() - RATE // 10 if since is None else since)
        found = []
        for at in range(0, len(samples) - RATE // 10 + 1, RATE // 10):
            part = samples[at : at + RATE // 10]
            turn = 2 * math.pi * hertz / RATE
            a = sum(s * math.cos(turn * n) for n, s in enumerate(part))
            b = sum(s * math.sin(turn * n) for n, s in enumerate(part))
            found.append(2 * math.hypot(a, b) / len(part) / 32768)
        return found


def loud(found):
    return max(found, default=0) > 0.02


class User(xlip.Xlip):
    def board(self):
        path = f"{os.environ['XDG_STATE_HOME']}/xiq/xsboard/board.json"
        return json.load(open(path)) if os.path.exists(path) else {"pads": []}

    def ours(self):
        """Our players that the sound server knows."""
        dump = json.loads(subprocess.run(["pw-dump"], capture_output=True, timeout=5).stdout)
        names = [(o.get("info") or {}).get("props", {}).get("node.name", "") for o in dump]
        return [name for name in names if name.startswith("xsboard")]

    def until_kept(self, name, key):
        e2e.until(f"{name} on {key}", lambda: (name, key) in [(p["name"], p["key"]) for p in self.board()["pads"]], 5)

    def sounds(self):
        """Two are put on the board, each with a key; one stops them."""
        self.discord = Ear(self.keep, "Discord")
        self.speakers = Ear(self.keep, "speakers", speakers=True)
        time.sleep(0.5)
        e2e.until("the board to open", lambda: self.ask("xsboard") == "open")
        time.sleep(1.5)
        self.shot("empty")
        self.keys.tap(A)
        time.sleep(0.8)
        self.shot("files")
        self.keys.tap(e2e.ENTER)
        time.sleep(1.2)
        self.shot("wants-a-key")
        self.keys.tap(NUM1)
        self.until_kept("Horn", "Num1")
        self.keys.tap(A)
        time.sleep(0.6)
        self.keys.tap(xlip.DOWN)
        self.keys.tap(e2e.ENTER)
        time.sleep(1.2)
        # One that is taken is not taken away, and another can be had.
        self.keys.tap(NUM1)
        self.until_kept("Drum", "Num1")
        self.keys.tap(K)
        self.keys.tap(NUM2)
        self.until_kept("Drum", "Num2")
        self.keys.tap(xlip.LEFT)
        self.keys.tap(K)
        self.keys.tap(NUM1)
        self.until_kept("Horn", "Num1")
        time.sleep(0.3)
        self.shot("two-keys")
        if loud(self.discord.hears(HORN, 0)) or loud(self.speakers.hears(HORN, 0)):
            raise e2e.Failed("a sound was heard while its key was chosen")
        self.keys.tap(ESCAPE)
        time.sleep(0.8)
        self.session.done("two sounds are on the board, each with its key")

    def pressed(self):
        """A key with another window in use: all hear it, and it types nothing."""
        self.click(xlip.TERMINAL)
        was = self.discord.now()
        self.keys.tap(NUM1)
        e2e.until("Discord to hear the horn", lambda: loud(self.discord.hears(HORN)), 3)
        first = next(n for n, s in enumerate(self.discord.samples(was)) if abs(s) > 300)
        print(f"      heard {first * 1000 // RATE} ms after the key")
        if not loud(self.speakers.hears(HORN)):
            raise e2e.Failed("the user does not hear it")
        # A game is started that listens too, and Discord is left.
        game = Ear(self.keep, "Overwatch")
        e2e.until("the game to hear it", lambda: loud(game.hears(HORN)), 3)
        game.leave()
        e2e.until("the horn to end", lambda: not loud(self.discord.hears(HORN)), 6)
        part = [round(p, 2) for p in self.discord.hears(HORN, was)]
        whole = sum(p > 0.02 for p in part) / 10
        print(f"      Discord heard {whole} s of 3 s: {part}")
        if not 2.8 <= whole <= 3.3:
            raise e2e.Failed(f"Discord heard {whole} s of it")
        e2e.until("the players to be gone", lambda: not self.ours(), 5)
        self.session.done("a key had all who hear the microphone hear its sound")

    def edited(self):
        """Only the sound of a clip, of what xlip was told to keep of it: with a
        key from there, and back to the clip."""
        self.open()
        self.keys.tap(xlip.E)
        time.sleep(0.8)
        self.keys.key(xlip.SHIFT, 1)
        for _ in range(3):
            self.keys.tap(xlip.RIGHT)
        self.keys.key(xlip.SHIFT, 0)
        self.keys.tap(I)
        time.sleep(1)
        self.shot("clip")
        self.keys.tap(K)
        board = lambda: [p["name"] for p in self.board()["pads"]]
        e2e.until("its sound on the board", lambda: "Overwatch" in board(), 5)
        time.sleep(0.8)
        self.shot("of-a-clip")
        self.keys.tap(NUM0)
        self.until_kept("Overwatch", "Num0")
        self.keys.tap(ESCAPE)
        time.sleep(1.2)
        self.shot("clip-again")
        if not self.up():
            raise e2e.Failed("xlip did not come back")
        self.leave()
        self.click(xlip.TERMINAL)
        was = self.discord.now()
        self.keys.tap(NUM0)
        e2e.until("Discord to hear what was kept", lambda: loud(self.discord.hears(AFTER)), 3)
        e2e.until("it to end", lambda: not loud(self.discord.hears(AFTER)), 6)
        if loud(self.discord.hears(BEFORE, was)):
            raise e2e.Failed("what was cut off is heard")
        whole = sum(p > 0.02 for p in self.discord.hears(AFTER, was)) / 10
        if not 2.7 <= whole <= 3.3:
            raise e2e.Failed(f"Discord heard {whole} s of 3 s")
        self.session.done("the sound of a clip was heard as it was edited")

    def together(self):
        """Two at once; one is stopped, by its name; then nobody listens."""
        self.keys.tap(NUM2)
        self.keys.tap(NUM1)
        e2e.until("both", lambda: loud(self.discord.hears(HORN)) and loud(self.discord.hears(DRUM)), 3)
        if self.ask("xsboard", "stop") != "stopped":
            raise e2e.Failed("they are not stopped")
        e2e.until("silence", lambda: not loud(self.discord.hears(HORN)) and not loud(self.discord.hears(DRUM)), 2)
        self.discord.leave()
        time.sleep(0.3)
        if self.ask("xsboard", "play", "drum") != "playing":
            raise e2e.Failed("it does not play by its name")
        e2e.until("the user alone to hear it", lambda: loud(self.speakers.hears(DRUM)), 3)
        if self.ours() != ["xsboard"]:
            raise e2e.Failed(f"with nobody listening there are {self.ours()}")
        # Discord comes back in the middle.
        self.discord = Ear(self.keep, "Discord")
        e2e.until("Discord to hear the rest", lambda: loud(self.discord.hears(DRUM)), 3)
        self.ask("xsboard")
        time.sleep(1)
        self.shot("plays")
        self.ask("xsboard", "stop")
        e2e.until("the players to be gone", lambda: not self.ours(), 5)
        self.discord.leave()
        self.speakers.leave()
        self.session.done("they are heard together, stopped, and heard by who comes later")


if __name__ == "__main__":
    xlip.drive("xsboard", User, ["sounds", "pressed", "edited", "together", "alone"], prepare)
