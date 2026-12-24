#!/usr/bin/env python3
"""The driver of scripts/xlip.sh; run through e2e.sh in its place."""
# Places are on KWin's screen, for the size its window of xic gets.

import glob
import json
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
STAR, TWICE_AS_FAST, RECORD, KEY = (1452, 414), (1371, 472), (527, 917), (613, 917)
MORE_DAYS, YES = (1220, 917), (1007, 783)
F9, S, R, X = 67, 31, 19, 45


def strip(share):
    """A place on the strip, that far along it."""
    return 456 + 1008 * share, 739


def probe(path):
    """A video's width, height, seconds and pictures, all of them decoded."""
    ask = ["ffprobe", "-v", "error", "-count_frames", "-select_streams", "v", "-of", "json"]
    ask += ["-show_entries", "stream=width,height,nb_read_frames:format=duration", path]
    done = subprocess.run(ask, capture_output=True, text=True, timeout=30)
    if done.stderr.strip():
        raise e2e.Failed(f"{path}: {done.stderr.strip()}")
    said = json.loads(done.stdout)
    video = said["streams"][0]
    return video["width"], video["height"], float(said["format"]["duration"]), int(video["nb_read_frames"])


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

    def drag(self, start, end, hold=0.6):
        def move(x, y):
            self.keys.send(self.keys.fake, 9, struct.pack("ii", int(x) * 256, int(y) * 256))
            self.keys.roundtrip()
            time.sleep(0.02)

        move(*start)
        self.keys.send(self.keys.fake, 2, struct.pack("II", e2e.LEFT_BUTTON, 1))
        for i in range(1, 21):
            move(*(a + (b - a) * i / 20 for a, b in zip(start, end)))
        if hold:
            time.sleep(hold)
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
        print(f"      playing: xiq takes {self.cpu():.0f}% of a CPU")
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
        idle = self.cpu()
        print(f"      closed: xiq takes {idle:.1f}% of a CPU")
        if idle > 3:
            raise e2e.Failed("xiq is busy with xlip closed")
        left = [t for t in glob.glob(f"/proc/{self.bar()}/task/*/comm") if "xlip" in open(t).read()]
        if left:
            raise e2e.Failed("xlip's threads are left once it is closed")

    def click(self, at):
        self.keys.click(*(int(a) for a in at))
        time.sleep(0.3)

    def state(self, name):
        path = f"{os.environ['XDG_STATE_HOME']}/xiq/{name}.json"
        return json.load(open(path)) if os.path.exists(path) else {}

    def edits(self):
        """Every kind of change by hand, on a clip that then is as asked."""
        for path in glob.glob(f"{self.folder}/Shared/*"):
            os.remove(path)
        with open(f"{self.folder}/broken 2026-12-23 10-00-00.mp4", "wb") as out:
            out.write(b"no video at all" * 1000)
        self.open()
        self.shot("broken")
        self.keys.tap(e2e.SPACE)
        self.keys.tap(e2e.ENTER)
        self.keys.tap(DELETE)
        self.click(YES)
        e2e.until("the broken file to go", lambda: not glob.glob(f"{self.folder}/broken*"))
        self.session.done("a file that is no video is shown, not played, and deleted")

        time.sleep(0.5)
        names = sorted(os.path.basename(p) for p in glob.glob(f"{self.folder}/*.mp4"))
        self.click(STAR)
        starred = e2e.until("a star", lambda: self.state("xlip").get("stars"))[0]
        self.keys.tap(R)
        for key in (e2e.KEYS["a"], e2e.KEYS["b"]):
            self.keys.tap(key)
        self.keys.tap(e2e.ENTER)
        renamed = starred.replace("Overwatch", "Overwatchab")
        e2e.until("the new name", lambda: os.path.exists(f"{self.folder}/{renamed}"))
        if self.state("xlip")["stars"] != [renamed] or starred not in names:
            raise e2e.Failed("the star did not follow the name")
        self.session.done("a clip was starred, and renamed with its star")

        # Of 6 s: 0.6 off the start, 1.2 from the middle, twice as fast.
        self.drag(strip(0), strip(0.1), hold=0)
        self.drag(strip(0.5), strip(0.7), hold=0)
        self.keys.tap(X)
        self.click(TWICE_AS_FAST)
        self.shot("edited")
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.folder}/Shared/*.mp4"), 40)[0]
        width, height, seconds, count = probe(made)
        if (width, height) != (2560, 1600) or abs(seconds - 2.1) > 0.08 or abs(count - 126) > 4:
            raise e2e.Failed(f"the copy is {width}x{height}, {seconds} s, {count} pictures")
        self.session.done(f"cut and sped up by hand: {seconds:.2f} s of the 6")

        # Closed while one is made: it is finished, and said.
        self.keys.tap(ONE)
        self.keys.tap(e2e.ENTER)
        self.keys.tap(ESCAPE)
        e2e.until("the second copy", lambda: len(glob.glob(f"{self.folder}/Shared/*.mp4")) == 2, 40)
        time.sleep(1)
        self.shot("closed-early")
        newest = max(glob.glob(f"{self.folder}/Shared/*.mp4"), key=os.path.getmtime)
        link = "file://" + urllib.parse.quote(newest)
        e2e.until("it on the clipboard", lambda: self.paste().strip() == link, 5)
        self.session.done("closed while a copy was made, it was still made")

    def rules(self):
        """Clips go by the rule, once it is said, and not the starred one."""
        old = time.time() - 40 * 86400
        for path in glob.glob(f"{self.folder}/*.mp4"):
            os.utime(path, (old, old))
        mine = f"{self.folder}/holiday.mp4"
        with open(mine, "wb") as out:
            out.write(b"mine")
        os.utime(mine, (old, old))
        before = set(glob.glob(f"{self.folder}/*.mp4"))
        self.open()
        self.click(MORE_DAYS)
        self.shot("rule-asked")
        if set(glob.glob(f"{self.folder}/*.mp4")) != before or self.state("xlip").get("days"):
            raise e2e.Failed("the rule was taken without an answer")
        self.click(YES)
        e2e.until("the rule to be kept", lambda: self.state("xlip").get("days") == 1)
        time.sleep(0.5)
        left = {os.path.basename(p) for p in glob.glob(f"{self.folder}/*.mp4")}
        stars = set(self.state("xlip")["stars"])
        if left != stars | {"holiday.mp4"}:
            raise e2e.Failed(f"left are {left}")
        self.keys.tap(ESCAPE)
        time.sleep(0.8)
        self.session.done("a rule deleted the old clips, not the starred one nor the user's own file")

    def game(self):
        """Recording turned on and its key picked in xlip, a game played, its
        last seconds saved with that key and found in xlip."""
        self.open()
        self.click(RECORD)
        self.click(KEY)
        self.keys.tap(F9)
        time.sleep(1)
        self.shot("recorder")
        kept = self.state("xic")
        if kept.get("clips") != "on" or kept.get("clip-key") != "F9":
            raise e2e.Failed(f"xic was set {kept}")
        self.keys.tap(ESCAPE)
        time.sleep(0.8)
        script = 'i=0; while :; do i=$((i+1)); printf "\\033[4%dm\\033[2J\\033[H frame %d" $((i%8)) $i; sleep 0.02; done'
        game = ["foot", "--fullscreen", "--app-id=gamescope", "--title=Test: a/game", "sh", "-c", script]
        played = subprocess.Popen(game, env=self.env, stderr=subprocess.DEVNULL)
        try:
            time.sleep(6)
            self.shot("game")
            before = set(glob.glob(f"{self.folder}/*.mp4"))
            self.keys.tap(F9)
            new = e2e.until("a clip", lambda: set(glob.glob(f"{self.folder}/*.mp4")) - before, 8).pop()
            time.sleep(1)
            self.shot("saved")
            width, height, seconds, count = probe(new)
            print(f"      {os.path.basename(new)}: {width}x{height}, {seconds:.1f} s, {count} pictures")
            if seconds < 4 or count < 100:
                raise e2e.Failed("the clip lacks what was played")
            # Again at once, and a third.
            for _ in range(2):
                self.keys.tap(F9)
                time.sleep(1.5)
            more = set(glob.glob(f"{self.folder}/*.mp4")) - before
            if len(more) != 3 or [p for p in more if probe(p)[3] < 100]:
                raise e2e.Failed(f"three presses gave {more}")
        finally:
            played.terminate()
            played.wait(5)
        self.session.done("a game was recorded and its last seconds saved, three times")
        e2e.until("the recorder to end", lambda: not self.recorders())
        self.open()
        self.keys.tap(e2e.SPACE)
        time.sleep(1.2)
        self.shot("recorded")
        self.keys.tap(ESCAPE)
        time.sleep(0.8)
        self.session.done("the recorder ended with the game, and xlip plays the clip")

    def odd(self):
        """A size no codec likes: xic's window made smaller by its corner."""
        self.drag((1600, 954), (1487, 881), hold=0)
        time.sleep(1)
        before = set(glob.glob(f"{self.folder}/*.mp4"))
        game = ["foot", "--fullscreen", "--app-id=gamescope", "--title=Odd", "-o", "colors-dark.background=c02020"]
        script = 'while :; do date +%N; sleep 0.02; done'
        played = subprocess.Popen([*game, "sh", "-c", script], env=self.env, stderr=subprocess.DEVNULL)
        try:
            time.sleep(4)
            self.shot("odd")
            self.keys.tap(F9)
            new = e2e.until("a clip", lambda: set(glob.glob(f"{self.folder}/*.mp4")) - before, 8).pop()
        finally:
            played.terminate()
            played.wait(5)
        width, height, _, _ = probe(new)
        if (width % 16, height % 16) == (0, 0):
            raise e2e.Failed(f"{width}x{height} is no odd size")
        last = ["ffmpeg", "-loglevel", "error", "-sseof", "-0.5", "-i", new, "-frames:v", "1"]
        last += ["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]
        data = subprocess.run(last, capture_output=True, timeout=20).stdout
        # The game's red to the very last row and column.
        for x, y in ((width - 1, height // 2), (width - 1, height - 1), (width - 200, height - 1)):
            at = (y * width + x) * 3
            red, green, blue = data[at : at + 3]
            if abs(red - 0xC0) > 14 or green > 50 or blue > 50:
                raise e2e.Failed(f"{width}x{height}: {x},{y} is {red},{green},{blue}")
        self.session.done(f"a screen of {width}x{height} is recorded to its edges, in its colours")

    def cpu(self):
        """The bar's share of one CPU over a second and a half."""

        def ticks():
            with open(f"/proc/{self.bar()}/stat") as stat:
                fields = stat.read().rsplit(") ", 1)[1].split()
            return int(fields[11]) + int(fields[12])

        before = ticks()
        time.sleep(1.5)
        return (ticks() - before) / os.sysconf("SC_CLK_TCK") / 1.5 * 100

    def recorders(self):
        ask = ["pgrep", "-f", "-g", str(os.getpgrp()), "xic clip"]
        return subprocess.run(ask, capture_output=True, text=True).stdout.split()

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
        xlip = Xlip(session, keys, keep, folder)
        for part in (xlip.check, xlip.edits, xlip.rules, xlip.game, xlip.odd):
            part()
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
