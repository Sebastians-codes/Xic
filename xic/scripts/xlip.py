#!/usr/bin/env python3
"""The driver of scripts/xlip.sh; run through e2e.sh in its place."""
# Places are on KWin's screen, for the size its window of xic gets.

import glob
import json
import os
import shutil
import struct
import subprocess
import sys
import time
import urllib.parse

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402

REPO = os.path.realpath(f"{os.path.dirname(os.path.abspath(__file__))}/../..")
XIQ = os.environ.get("XLIP_XIQ") or f"{REPO}/xiq/target/release/xiq"
ESCAPE, DELETE, HOME, ONE, ZERO, F = 1, 111, 102, 2, 11, 33
# The panel's top left on KWin's screen, and its places, which the preview of
# xiq's tests says with XIQ_PLACES=1 XIQ_SCREEN=1280x800 XIQ_PLACE=0.
PANEL = (328, 198)


def at(x, y):
    return PANEL[0] + x, PANEL[1] + y


PLAYER, TERMINAL = at(1030, 200), (700, 168)
STAR, YES, SAVE = at(1215, 346), at(1130, 672), at(978, 717)
# Beside the editor's player: with nothing picked, with a cut, and with the
# frame of the whole.
TWICE_AS_FAST, FADE, TALL = at(1168, 138), at(1032, 138), at(1088, 138)
UNDO, REDO = at(946, 40), at(1016, 40)
# Under the gear.
RECORD, KEY, MORE_DAYS, YES_RULE = at(581, 133), at(515, 179), at(1172, 357), at(1024, 484)
RECORD_NOW, SMOOTHER = at(953, 133), at(1141, 239)
ONLY_SOUND, SOUND_KEY = at(581, 421), at(515, 467)
# The first window's on the panel that asks what to record.
TILE = (640, 700)
NEXT_CARD = at(420, 165)
SAVE_EDITED = at(1184, 442)
# The switch of the second of two programs that were recorded alone.
SECOND_PROGRAM = at(48, 700)
CTRL, SHIFT = 29, 42
F8, F10, F9, S, R, X, A, M, LEFT, RIGHT, DOWN, TAB, E = 66, 68, 67, 31, 19, 45, 30, 50, 105, 106, 108, 15, 18
B, J, P, T = 48, 36, 25, 20
# Before the lane of the music, with one track or none.
ADD_MUSIC = at(210, 677)


def lane(k, share=None):
    """The switch of one of seven tracks, or a place on its lane, that far
    along it."""
    return at(48 if share is None else 244 + 984 * share, 625 + 14 * k)


def strip(share, y=574):
    """A place on the strip, that far along it."""
    return at(244 + 984 * share, y)


# How high the strip is over seven tracks, where the handles of its parts are
# over one, and the bar under the lanes.
OVER_SEVEN, HANDLES, ROLL = 517, 550, 729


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
    """Three clips as xic saves them, a second apart in time, and copies of
    them for `again`."""
    os.makedirs(folder)
    os.makedirs(f"{folder}/../made")
    for i in range(3):
        path = f"{folder}/Overwatch 2026-12-2{i} 21-0{i}-16.mp4"
        source = f"testsrc2=s=2560x1600:r=60:d=6,hue=h={i * 100}"
        make = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", source]
        make += ["-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-b:v", "40M", path]
        subprocess.run(make, check=True, timeout=60)
        shutil.copy(path, f"{folder}/../made/")
        os.utime(path, (time.time() - 100 + i, time.time() - 100 + i))


def again(folder, hour):
    """The three clips once more, later in the day: a part that looks at them
    is then not shown what another part did to the first ones. The one with
    many voices goes: its lanes put all in another place."""
    for path in glob.glob(f"{folder}/*12-00-00.mp4"):
        os.remove(path)
    made = []
    for i, path in enumerate(sorted(glob.glob(f"{folder}/../made/*.mp4"))):
        made.append(f"{folder}/{os.path.basename(path).replace(' 21-', f' {hour}-')}")
        shutil.copy(path, made[-1])
        os.utime(made[-1], (time.time() - 50 + i, time.time() - 50 + i))
    return made


def voices(path):
    """A clip with the sound of seven programs, one of them silent, as xic
    saves it: as it was recorded, each on a track of its name."""
    beat = "0.5*sin(880*PI*t)*exp(-6*mod(t,{}))"
    sounds = [
        ("Overwatch", "0.4*(random(0)-0.5)*(1+sin(2*t))"),
        ("Discord", "0.3*sin(600*PI*t)*gt(sin(5*t),0.2)*lt(mod(t,4),2.5)"),
        ("Spotify", beat.format(0.5)),
        ("A browser with quite a long name", beat.format(1.7)),
        ("Microphone", "0.02*sin(500*PI*t)*gt(sin(3*t),0)"),
        ("mpv", "0"),
        ("Others", beat.format(3)),
    ]
    make = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=2560x1600:r=60:d=6"]
    for _, wave in sounds:
        make += ["-f", "lavfi", "-i", f"aevalsrc='{wave}':s=48000:d=6"]
    for k in range(len(sounds) + 1):
        make += ["-map", str(k)]
    for k, (name, _) in enumerate(sounds):
        make += [f"-metadata:s:a:{k}", f"handler_name={name}"]
    make += ["-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-b:v", "40M"]
    subprocess.run([*make, "-c:a", "pcm_s16le", "-ac", "2", path], check=True, timeout=60)


def heard(path, volume):
    """Gives a clip a sound, that much louder than an eighth of the loudest."""
    new = f"{path}.mp4"
    sound = ["-f", "lavfi", "-i", f"sine=f=1000:d=6:r=48000,volume={volume}"]
    make = ["ffmpeg", "-y", "-loglevel", "error", "-i", path, *sound, "-c:v", "copy", "-c:a", "aac", new]
    subprocess.run(make, check=True, timeout=20)
    shutil.copystat(path, new)
    os.replace(new, path)


def tone(path, hertz, at, track=0):
    """How loud a tone is in half a second of a file's track, in dB."""
    ask = ["ffmpeg", "-nostdin", "-hide_banner", "-ss", str(at), "-t", "0.5", "-i", path, "-map", f"0:a:{track}"]
    ask += ["-af", f"bandpass=f={hertz}:w=60,volumedetect", "-f", "null", "-"]
    said = subprocess.run(ask, capture_output=True, text=True, timeout=20, check=True).stderr
    return float(said.split("mean_volume:")[1].split()[0])


def picture(path, at):
    """What a file shows then, very small."""
    ask = ["ffmpeg", "-nostdin", "-loglevel", "error", "-ss", str(at), "-i", path, "-frames:v", "1"]
    ask += ["-vf", "scale=16:10", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]
    return subprocess.run(ask, capture_output=True, timeout=20, check=True).stdout


def streams(path):
    ask = ["ffprobe", "-v", "error", "-show_entries", "stream=codec_name,width", "-of", "json", path]
    said = json.loads(subprocess.run(ask, capture_output=True, text=True, timeout=30).stdout)
    return [(s["codec_name"], s.get("width")) for s in said["streams"]]


def threads(pid):
    """The CPU time of each thread, in ticks."""
    found = {}
    for stat in glob.glob(f"/proc/{pid}/task/*/stat"):
        name, fields = open(stat).read().split("(", 1)[1].rsplit(") ", 1)
        fields = fields.split()
        found[name] = found.get(name, 0) + int(fields[11]) + int(fields[12])
    return found


class Xlip:
    def __init__(self, session, keys, keep, folder, xic):
        self.xic = xic
        self.session, self.keys, self.keep, self.folder = session, keys, keep, folder
        # What is copied lies in the cache, what is saved beside the clips.
        self.pasted, self.saved = f"{os.environ['XDG_CACHE_HOME']}/xiq/pasted", f"{folder}/Shared"
        self.env = dict(os.environ, WAYLAND_DISPLAY="wayland-0")

    def shot(self, name):
        shot = e2e.screenshot()
        e2e.save(shot, f"{self.keep}/{name}.ppm")
        return shot

    def dot(self):
        """Where the bar says that something is recorded: behind the date,
        which is not as long every day."""
        width, _, stride, data = e2e.screenshot()
        red = []
        for y in range(150, 200):
            for x in range(width // 4, width * 3 // 4):
                r, g, b = data[y * stride + x * 4 : y * stride + x * 4 + 3]
                if r > 180 and g < 90 and b < 90:
                    red.append((x, y))
        if len(red) < 20:
            raise e2e.Failed("there is no dot in the bar")
        return tuple(sum(at) // len(red) for at in zip(*red))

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
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp4"), 40)[0]
        size = os.path.getsize(made)
        if not 1_000_000 < size <= 10_000_000:
            raise e2e.Failed(f"the copy is {size} bytes")
        link = "file://" + urllib.parse.quote(made)
        e2e.until("the copy on the clipboard", lambda: self.paste().strip() == link)
        time.sleep(0.5)
        self.shot("made")
        if os.path.exists(self.saved):
            raise e2e.Failed(f"what was only copied is saved: {os.listdir(self.saved)}")
        self.session.done(f"a copy of {size / 1e6:.1f} MB was made and copied, and nothing saved")

        self.click(SAVE)
        kept = e2e.until("the saved one", lambda: glob.glob(f"{self.saved}/*.mp4"), 5)
        self.shot("saved-too")
        if [os.path.basename(path) for path in kept] != [os.path.basename(made)] or not os.path.samefile(kept[0], made):
            raise e2e.Failed(f"saved is {kept}, copied {made}")
        self.session.done("and saved once that was asked for, as the same file")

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
        time.sleep(1)
        if not self.up():
            raise e2e.Failed("xlip did not come back after the drop")
        self.session.done("it was dragged onto a terminal, which had the keys then, and xlip came back")

        self.move(PLAYER)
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
        if self.up():
            raise e2e.Failed("xlip's threads are left once it is closed")

    def up(self):
        """Whether xlip is open: closed, it has no threads."""
        return any("xlip" in open(t).read() for t in glob.glob(f"/proc/{self.bar()}/task/*/comm"))

    def move(self, to):
        self.keys.send(self.keys.fake, 9, struct.pack("ii", *(int(a) * 256 for a in to)))
        self.keys.roundtrip()
        time.sleep(0.2)

    def beside(self):
        """xlip stays open while one works in something else, and Escape
        closes it only from within."""
        wrote = f"{os.environ['HOME']}/beside"

        def terminal(n):
            shell = ["foot", "sh", "-c", f'read -r line; echo "$line" >"{wrote}{n}"; sleep 60']
            return subprocess.Popen(shell, env=self.env, stderr=subprocess.DEVNULL)

        def typed(n, text):
            self.keys.type(text + "\n")
            got = lambda: os.path.exists(f"{wrote}{n}") and open(f"{wrote}{n}").read().strip().lstrip("\x1b") == text
            e2e.until(f"{text!r} to reach terminal {n}", got, 3)

        opened = []
        try:
            opened.append(terminal(1))
            time.sleep(1)
            self.move(TERMINAL)
            self.open()
            rises = self.shot("beside")
            # It has the keys as it opens, though the mouse is on a window.
            self.keys.tap(E)
            time.sleep(0.6)
            if self.shot("beside-edit")[3] == rises[3]:
                raise e2e.Failed("xlip has no keys as it opens")
            # The next window that opens has them, as any does.
            opened.append(terminal(2))
            time.sleep(1.2)
            typed(2, "abba")
            self.keys.tap(ESCAPE)
            self.keys.tap(ESCAPE)
            time.sleep(0.8)
            if not self.up():
                raise e2e.Failed("Escape in a terminal closed xlip")
            self.shot("beside-typed")
            self.session.done("a terminal was typed into while xlip was open")
            # Over it, the launcher has the screen and the keys, then xlip again.
            self.move(PLAYER)
            self.ask("launcher", "open")
            time.sleep(0.8)
            self.shot("beside-launcher")
            self.keys.tap(ESCAPE)
            time.sleep(0.8)
            if self.ask("launcher", "close") != "closed" or not self.up():
                raise e2e.Failed("the launcher's Escape was xlip's")
            self.shot("beside-back")
            # Out of the editor, then out of xlip.
            self.move(TERMINAL)
            self.move(PLAYER)
            self.keys.tap(ESCAPE)
            time.sleep(0.5)
            if not self.up():
                raise e2e.Failed("one Escape closed the editor and xlip")
            self.keys.tap(ESCAPE)
            e2e.until("xlip to close", lambda: not self.up(), 3)
            self.session.done("and Escape closed it, once the mouse was on it again")
        finally:
            for shell in opened:
                shell.terminate()
                shell.wait(5)
        time.sleep(1)

    def leave(self):
        """Out of what is picked, of the editor and of xlip."""
        for _ in range(6):
            self.keys.tap(ESCAPE)
            time.sleep(0.6)
            if not self.up():
                return
        raise e2e.Failed("Escape does not close xlip")

    def click(self, at):
        self.keys.click(*(int(a) for a in at))
        time.sleep(0.3)

    def state(self, name):
        path = f"{os.environ['XDG_STATE_HOME']}/xiq/{name}.json"
        return json.load(open(path)) if os.path.exists(path) else {}

    def edits(self):
        """Every kind of change by hand, on a clip that then is as asked."""
        for path in glob.glob(f"{self.pasted}/*"):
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
        self.keys.tap(E)
        time.sleep(0.5)
        self.drag(strip(0), strip(0.1), hold=0)
        self.drag(strip(0.5), strip(0.7), hold=0)
        self.keys.tap(X)
        self.keys.tap(ESCAPE)
        self.click(TWICE_AS_FAST)
        self.shot("edited")
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp4"), 40)[0]
        width, height, seconds, count = probe(made)
        if (width, height) != (2560, 1600) or abs(seconds - 2.1) > 0.08 or abs(count - 126) > 4:
            raise e2e.Failed(f"the copy is {width}x{height}, {seconds} s, {count} pictures")
        self.session.done(f"cut and sped up by hand: {seconds:.2f} s of the 6")

        # Closed while one is made: it is finished, and said.
        self.keys.tap(ONE)
        self.keys.tap(e2e.ENTER)
        self.shot("sizes")
        for _ in range(3):
            self.keys.tap(ESCAPE)
        e2e.until("the second copy", lambda: len(glob.glob(f"{self.pasted}/*.mp4")) == 2, 40)
        time.sleep(1)
        self.shot("closed-early")
        newest = max(glob.glob(f"{self.pasted}/*.mp4"), key=os.path.getmtime)
        link = "file://" + urllib.parse.quote(newest)
        e2e.until("it on the clipboard", lambda: self.paste().strip() == link, 5)
        self.session.done("closed while a copy was made, it was still made")

    def ways(self):
        """A clip plays under the pointer; a cut fades, is undone, and done
        again; what is copied is as long as that makes it."""
        for path in glob.glob(f"{self.pasted}/*"):
            os.remove(path)
        mine = again(self.folder, 22)
        self.open()

        def card(shot):
            _, _, stride, pixels = shot
            x, y = NEXT_CARD
            return [pixels[row * stride + (x - 80) * 4 : row * stride + (x + 80) * 4] for row in range(y - 50, y + 30)]

        self.keys.send(self.keys.fake, 9, struct.pack("ii", *(int(a) * 256 for a in NEXT_CARD)))
        self.keys.roundtrip()
        time.sleep(1.5)
        first = card(self.shot("glance"))
        time.sleep(0.5)
        if card(self.shot("glance-on")) == first:
            raise e2e.Failed("nothing plays under the pointer")
        self.session.done("a clip plays while the pointer is on it")
        self.keys.tap(E)
        time.sleep(0.5)
        self.drag(strip(0.4), strip(0.6), hold=0)
        self.shot("part")
        self.keys.tap(X)
        time.sleep(0.3)
        self.click(FADE)
        self.shot("fade")
        for _ in range(2):
            self.click(UNDO)
        self.shot("undone")
        for _ in range(2):
            self.click(REDO)
        self.shot("redone")
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp4"), 30)[0]
        seconds = probe(made)[2]
        if abs(seconds - 4.3) > 0.08:
            raise e2e.Failed(f"the copy is {seconds} s")
        self.session.done(f"a cut that fades was undone and done again: {seconds:.2f} s of the 6")
        self.leave()
        for path in [*mine, made]:
            os.remove(path)

    def sound(self):
        """A clip many are heard in: mixed on its lanes, by mouse and keys."""
        voices(f"{self.folder}/Overwatch 2026-12-24 12-00-00.mp4")
        self.open()
        self.shot("sound-row")
        self.keys.tap(A)
        time.sleep(0.6)
        self.shot("lanes")
        # Discord on, its slider dragged to twice as loud; Spotify by the
        # keys, on and quieter; the browser silent for a part of it.
        self.click(lane(1))
        x, y = lane(1)
        self.drag((x + 122, y), (x + 150, y), hold=0)
        self.keys.tap(DOWN)
        self.keys.tap(M)
        for _ in range(10):
            self.keys.tap(LEFT)
        self.click(lane(3))
        self.drag(lane(3, 0.3), lane(3, 0.6), hold=0)
        self.shot("picked")
        self.keys.tap(X)
        self.keys.tap(e2e.SPACE)
        time.sleep(2)
        self.shot("mixing")
        self.keys.tap(e2e.SPACE)
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*12-00-00*.mp4"), 20)[0]
        heard = streams(made)
        if heard != [("h264", 2560), ("aac", None)]:
            raise e2e.Failed(f"the copy has {heard}")
        # Beside what is only noise: Discord, Spotify and the browser as they
        # begin, of which two have the same tone.
        loud = {hertz: tone(made, hertz, 0.05) for hertz in (300, 375, 440)}
        print(f"      in the copy: {loud} dB")
        if min(loud[300], loud[440]) - loud[375] < 6:
            raise e2e.Failed(f"not all that were on are heard: {loud} dB")
        time.sleep(0.5)
        self.shot("mixed")
        self.session.done("four of seven programs were mixed on their lanes into one sound")
        self.leave()

    def dragged(self):
        """Along the timeline while it plays, there and back at a mouse's pace:
        one player at most, and it plays on where the button is let go."""
        voices(f"{self.folder}/Overwatch 2026-12-24 12-00-00.mp4")
        self.open()
        time.sleep(1)
        self.keys.tap(E)
        time.sleep(0.5)
        self.keys.tap(e2e.SPACE)
        time.sleep(1)
        before, most = self.shot("dragged-from")[3], 0
        move = lambda share: self.keys.send(self.keys.fake, 9, struct.pack("ii", *(int(a * 256) for a in strip(share, OVER_SEVEN))))
        move(0.1)
        self.keys.send(self.keys.fake, 2, struct.pack("II", e2e.LEFT_BUTTON, 1))
        self.keys.roundtrip()
        for step in range(600):
            far = step % 300 / 300
            move(0.1 + 0.6 * (far if step < 300 else 1 - far))
            self.keys.roundtrip()
            time.sleep(0.001)
            if step % 10 == 0:
                most = max(most, self.players())
        self.keys.send(self.keys.fake, 2, struct.pack("II", e2e.LEFT_BUTTON, 0))
        self.keys.roundtrip()
        time.sleep(1)
        on = self.shot("dragged-to")[3]
        time.sleep(0.4)
        print(f"      at most {most} ffmpegs at once")
        if most > 3:
            raise e2e.Failed(f"{most} ffmpegs at once")
        if on == before or self.shot("dragged-on")[3] == on:
            raise e2e.Failed("it does not play on")
        self.keys.tap(e2e.SPACE)
        self.leave()
        e2e.until("the players to end", lambda: not self.players(), 3)
        time.sleep(0.8)
        self.session.done("dragged along while it plays, there is one player, which goes on from there")

    def players(self):
        """The ffmpegs xlip has at work on the clips."""
        found = 0
        for path in glob.glob("/proc/[0-9]*/cmdline"):
            try:
                told = open(path, "rb").read()
            except OSError:
                continue
            found += told.startswith(b"ffmpeg") and self.folder.encode() in told
        return found

    def zoom(self):
        """The wheel along the strip and with Ctrl closer to it, sideways and by
        the bar below, and the pictures of the part it shows."""
        voices(f"{self.folder}/Overwatch 2026-12-24 12-00-00.mp4")
        self.open()
        self.keys.tap(E)
        time.sleep(0.5)
        self.keys.click(*(int(a) for a in strip(0.6, OVER_SEVEN)))
        time.sleep(0.6)
        x0, y0 = (int(a) for a in strip(0.02, OVER_SEVEN))
        x1, y1 = (int(a) for a in strip(0.98, OVER_SEVEN))

        def seen(name):
            """The strip alone: anything may be said elsewhere."""
            time.sleep(1.2)
            _, _, stride, data = self.shot(name)
            rows = range(y0 - 30, y1 + 30, 6)
            return b"".join(data[y * stride + x0 * 4 : y * stride + x1 * 4] for y in rows)

        def wheel(steps, axis=0):
            for _ in range(abs(steps)):
                by = 15 if steps > 0 else -15
                self.keys.send(self.keys.fake, 3, struct.pack("Ii", axis, by * 256))
                self.keys.roundtrip()
                time.sleep(0.05)

        far = seen("far")
        wheel(4)
        if seen("far-still") != far:
            raise e2e.Failed("all of it was there, and yet it moved")
        self.keys.key(CTRL, 1)
        wheel(-8)
        self.keys.key(CTRL, 0)
        close = seen("close")
        if close == far:
            raise e2e.Failed("nothing is closer")
        wheel(3)
        along = seen("along")
        wheel(-3, axis=1)
        if along == close or seen("back") != close:
            raise e2e.Failed("the wheel does not go along it and back")
        # The bar below, from its middle, where the part shown is.
        x, y = strip(0.6, ROLL)
        self.drag((x, y), (x - 200, y), hold=0)
        if seen("pulled") == close:
            raise e2e.Failed("the bar pulls nothing")
        self.keys.tap(A)
        time.sleep(0.6)
        self.shot("close-sound")
        self.leave()
        self.session.done("the strip was looked at closer, and gone along")

    def settings(self):
        """The last of the tabs."""
        for _ in range(2):
            self.keys.tap(TAB)
        time.sleep(0.4)

    def tools(self):
        """Half of a clip taken out by its split, the rest made tall, written
        on, joined with two that fade in and put under two songs: all of it in
        one copy."""
        for path in glob.glob(f"{self.pasted}/*"):
            os.remove(path)
        music = f"{os.environ['HOME']}/Music"
        os.makedirs(music, exist_ok=True)
        song = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=f=500:d=20", f"{music}/a song.flac"]
        subprocess.run(song, check=True, timeout=20)
        mine = again(self.folder, 23)
        self.open()
        self.keys.tap(E)
        time.sleep(0.5)
        self.click(strip(0.5))
        self.keys.tap(B)
        self.click(strip(0.75))
        self.shot("split")
        self.keys.tap(DELETE)
        time.sleep(0.3)
        self.shot("half")
        self.keys.tap(P)
        time.sleep(0.4)
        self.click(TALL)
        self.shot("tall")
        self.keys.tap(T)
        time.sleep(0.4)
        self.keys.type("abba\n")
        time.sleep(0.3)
        self.shot("written")
        # Two more, so that the copy is made by more than one program. (Each
        # day has two; the project then comes before all of them.)
        for along in (2, 5):
            self.keys.tap(J)
            time.sleep(0.5)
            for _ in range(along):
                self.keys.tap(RIGHT)
            self.keys.tap(e2e.ENTER)
            time.sleep(1.5)
        self.shot("joined")
        self.keys.tap(HOME)
        time.sleep(0.4)
        self.click(ADD_MUSIC)
        time.sleep(0.6)
        self.shot("songs")
        self.keys.tap(e2e.ENTER)
        time.sleep(1.5)
        # Another there gives way to the first and has the rest.
        self.click(ADD_MUSIC)
        time.sleep(0.6)
        self.keys.tap(e2e.ENTER)
        time.sleep(1.5)
        still = self.shot("music")
        self.keys.tap(e2e.SPACE)
        time.sleep(1.5)
        if self.shot("all-playing")[3] == still[3]:
            raise e2e.Failed("nothing plays")
        self.keys.tap(e2e.SPACE)
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp4"), 60)[0]
        width, height, seconds, count = probe(made)
        heard = streams(made)
        shutil.copy(made, f"{self.keep}/tools.mp4")
        # The songs are one tone, so where they overlap it is up to 3 dB more.
        loud = [tone(made, 500, at) for at in (2.0, 5.0, 6.7, 9.0, 12.0)]
        if max(loud) - min(loud) > 4 or min(loud) < -40:
            raise e2e.Failed(f"the songs are heard unevenly: {loud} dB")
        if (width, height) != (900, 1600) or abs(seconds - 13.4) > 0.12 or abs(count - 804) > 6 or heard != [("h264", 900), ("aac", None)]:
            raise e2e.Failed(f"the copy is {width}x{height}, {seconds} s, {count} pictures, {heard}")
        self.session.done(f"split, framed, written on, joined and put under music: {seconds:.2f} s of three clips")
        self.leave()
        for path in [*mine, made]:
            os.remove(path)

    def moved(self):
        """Three clips on one timeline: the last pulled before the others by its
        handle, a fade made longer by its knob, and the first picture shown
        made to come slowly by its corner."""
        for path in glob.glob(f"{self.pasted}/*"):
            os.remove(path)
        mine = again(self.folder, 20)
        self.open()
        self.keys.tap(E)
        time.sleep(0.5)
        # (Each day has two of the same picture, and what is joined comes
        # before all of them.)
        for along in (2, 5):
            self.keys.tap(J)
            time.sleep(0.5)
            for _ in range(along):
                self.keys.tap(RIGHT)
            self.keys.tap(e2e.ENTER)
            time.sleep(1.5)
        self.shot("in-a-row")
        self.drag(strip(0.85, HANDLES), strip(0.02, HANDLES))
        time.sleep(0.5)
        self.shot("carried")
        made = []
        for name, pulled in (("as-they-come", None), ("faded", 1.0)):
            if pulled:
                # A second of the 18, which the two then have in common too.
                self.drag(strip(1 / 3), strip(1 / 3 + pulled / 18), hold=0)
                self.shot("pulled-knob")
            self.keys.tap(e2e.ENTER)
            new = e2e.until("a copy", lambda: set(glob.glob(f"{self.pasted}/*.mp4")) - set(made), 60).pop()
            made.append(new)
            time.sleep(0.5)
            self.shot(name)
        lengths = [probe(path)[2] for path in made]
        print(f"      as they come {lengths[0]:.2f} s, faded for longer {lengths[1]:.2f} s")
        if abs(lengths[0] - lengths[1] - 1.0) > 0.15:
            raise e2e.Failed(f"the copies are {lengths} s")
        seen = picture(made[0], 2)
        near = min(mine, key=lambda path: sum(abs(a - b) for a, b in zip(seen, picture(path, 2))))
        if near != mine[0]:
            raise e2e.Failed(f"first comes {near}")
        self.session.done("the last of three clips was pulled to the front, and a fade was made longer")
        self.leave()
        for path in [*mine, *made]:
            os.remove(path)

    def beats(self):
        """A cut made by key as a song plays is on its beat, and the keys go
        from one to the next."""
        music = f"{os.environ['HOME']}/Music"
        os.makedirs(music, exist_ok=True)
        beat = "aevalsrc='0.7*sin(120*PI*t)*exp(-20*mod(t,0.5))':d=20"
        song = f"{music}/a beat.flac"
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", beat, song], check=True, timeout=20)
        mine = again(self.folder, 18)
        self.open()
        for key in (E, HOME):
            self.keys.tap(key)
            time.sleep(0.5)
        self.click(ADD_MUSIC)
        time.sleep(0.6)
        for key in (B, E, A, T, e2e.ENTER):
            self.keys.tap(key)
        time.sleep(1.5)
        self.shot("beats")
        self.keys.tap(e2e.SPACE)
        time.sleep(1.9)
        self.keys.tap(B)
        time.sleep(0.6)
        self.keys.tap(e2e.SPACE)
        self.keys.tap(HOME)
        self.keys.key(SHIFT, 1)
        for _ in range(2):
            self.keys.tap(DOWN)
        self.keys.key(SHIFT, 0)
        self.keys.tap(B)
        time.sleep(0.5)
        self.shot("beats-cut")
        note = f"{os.environ['XDG_STATE_HOME']}/xiq/xlip/clips/{os.path.basename(mine[-1])}.json"
        cuts = [cut["from"] for cut in json.load(open(note))["cuts"]]
        print(f"      cut at {cuts}")
        if len(cuts) != 2 or abs(cuts[0] - 1) > 0.03 or cuts[1] < 1.2 or any(abs(at * 2 - round(at * 2)) > 0.06 for at in cuts):
            raise e2e.Failed(f"cut at {cuts}")
        self.session.done("cut on the beat, as it played and by the keys")
        self.leave()
        for path in [*mine, song]:
            os.remove(path)

    def spoken(self):
        """A recording of sound alone, a second each at 440, 2200 and 440
        hertz: its middle is cut out by the keys, and what is copied and what
        is saved is an MP3 without it. A clip does not go on with it."""
        for path in glob.glob(f"{self.pasted}/*"):
            os.remove(path)
        folder = f"{os.environ['HOME']}/Music/Recordings"
        os.makedirs(folder, exist_ok=True)
        path = f"{folder}/Sound 2026-12-24 23-00-00.wav"
        wave = "0.3*sin(2*PI*if(between(t,1,2),2200,440)*t)*(0.4+0.6*abs(sin(5*t)))"
        make = ["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", f"aevalsrc='{wave}':s=48000:d=3"]
        subprocess.run([*make, "-ac", "2", path], check=True, timeout=20)
        self.open()
        self.shot("sound-listed")
        self.keys.tap(E)
        time.sleep(0.8)
        self.keys.tap(e2e.SPACE)
        time.sleep(0.6)
        self.shot("sound-plays")
        self.keys.tap(e2e.SPACE)
        self.drag(strip(1 / 3), strip(2 / 3), hold=0)
        self.keys.tap(X)
        time.sleep(0.3)
        self.shot("sound-cut")
        self.keys.tap(ESCAPE)
        # There is no picture to be cropped, and it says so.
        self.keys.tap(P)
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp3"), 20)[0]
        low, high = tone(made, 440, 0.2), tone(made, 2200, 0.2)
        if [codec for codec, _ in streams(made)] != ["mp3"] or low - high < 20 or tone(made, 2200, 1.2) > low - 20:
            raise e2e.Failed(f"the copy has {streams(made)}, {low} dB at 440 hertz and {high} at 2200")
        e2e.until("it on the clipboard", lambda: self.paste().strip().endswith(".mp3"), 5)
        self.click(SAVE_EDITED)
        saved = e2e.until("it to be saved", lambda: glob.glob(f"{folder}/Shared/*.mp3"), 5)[0]
        time.sleep(0.4)
        self.shot("sound-saved")
        self.session.done(f"a recording of sound was cut, copied and saved as {os.path.basename(saved)}")
        self.leave()
        os.remove(path)

    def several(self):
        """Two of three parts are picked with Ctrl held: they are pulled
        together, cut out together, and back with one step."""
        for path in glob.glob(f"{self.pasted}/*"):
            os.remove(path)
        mine = again(self.folder, 17)
        self.open()
        self.keys.tap(E)
        time.sleep(0.6)
        for third in (1, 2):
            self.click(strip(third / 3))
            self.keys.tap(B)
            time.sleep(0.4)
        self.keys.key(CTRL, 1)
        for middle in (1 / 6, 5 / 6):
            self.click(strip(middle, HANDLES))
        self.keys.key(CTRL, 0)
        time.sleep(0.3)
        self.shot("several")
        self.drag(strip(5 / 6, HANDLES), strip(0.4, HANDLES))
        time.sleep(0.6)
        self.shot("several-moved")
        note = f"{os.environ['XDG_STATE_HOME']}/xiq/xlip/clips/{os.path.basename(mine[-1])}.json"
        order = [round(shot["from"]) for shot in json.load(open(note))["shots"]]
        if order != [0, 4, 2]:
            raise e2e.Failed(f"the parts come as {order}")
        self.keys.tap(DELETE)
        time.sleep(0.4)
        self.shot("several-gone")
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp4"), 40)[0]
        seconds = probe(made)[2]
        if abs(seconds - 2) > 0.1:
            raise e2e.Failed(f"{seconds} s are left")
        self.click(UNDO)
        time.sleep(0.6)
        if any(cut["to"] > cut["from"] for cut in json.load(open(note))["cuts"]):
            raise e2e.Failed("not all came back at once")
        self.session.done("two of three parts were moved, cut out and brought back together")
        self.leave()
        for path in [*mine, made]:
            os.remove(path)

    def kept(self):
        """Two clips joined are there, and as they were, after the shell was
        killed, one as loud as the other; and deleting that leaves the clips."""
        for path in glob.glob(f"{self.pasted}/*"):
            os.remove(path)
        mine = again(self.folder, 19)
        for path, volume in zip(mine, (4, 0.4, 4)):
            heard(path, volume)
        projects = f"{os.environ['XDG_STATE_HOME']}/xiq/xlip/projects"
        before = set(glob.glob(f"{projects}/*"))
        self.open()
        for key in (E, J, RIGHT, RIGHT, e2e.ENTER):
            self.keys.tap(key)
            time.sleep(0.5)
        new = e2e.until("the project", lambda: set(glob.glob(f"{projects}/*.json")) - before, 3)
        time.sleep(1)
        self.shot("project")
        old = self.bar()
        os.kill(int(old), 9)
        e2e.until("another shell", lambda: self.bar() not in (None, old), 10)
        time.sleep(1)
        self.open()
        self.shot("project-again")
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp4"), 40)[0]
        seconds = probe(made)[2]
        if abs(seconds - 11.2) > 0.1 or " mix " not in made:
            raise e2e.Failed(f"the copy is {made}, {seconds} s")
        loud = [tone(made, 1000, at) for at in (2, 8)]
        print(f"      of two 20 dB apart: {loud} dB")
        if abs(loud[0] - loud[1]) > 1.5:
            raise e2e.Failed(f"one is louder than the other: {loud} dB")
        self.keys.tap(DELETE)
        time.sleep(0.4)
        self.shot("project-asked")
        self.keys.tap(e2e.ENTER)
        e2e.until("the project to go", lambda: set(glob.glob(f"{projects}/*")) == before, 3)
        time.sleep(0.5)
        self.shot("project-gone")
        if not all(os.path.exists(path) for path in mine):
            raise e2e.Failed("a clip went with the project")
        self.session.done(f"two clips joined were still a project of {seconds:.2f} s after the shell was killed")
        self.leave()
        for path in [*mine, made]:
            os.remove(path)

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
        self.settings()
        self.click(MORE_DAYS)
        self.shot("rule-asked")
        if set(glob.glob(f"{self.folder}/*.mp4")) != before or self.state("xlip").get("days"):
            raise e2e.Failed("the rule was taken without an answer")
        self.click(YES_RULE)
        e2e.until("the rule to be kept", lambda: self.state("xlip").get("days") == 1)
        time.sleep(0.5)
        left = {os.path.basename(p) for p in glob.glob(f"{self.folder}/*.mp4")}
        stars = set(self.state("xlip")["stars"])
        if left != stars | {"holiday.mp4"}:
            raise e2e.Failed(f"left are {left}")
        self.leave()
        self.session.done("a rule deleted the old clips, not the starred one nor the user's own file")

    def game(self):
        """Recording turned on and its key picked in xlip, a game played, its
        last seconds saved with that key and found in xlip."""
        self.open()
        self.settings()
        self.click(RECORD)
        self.click(KEY)
        self.keys.tap(F9)
        time.sleep(1)
        self.click(SMOOTHER)
        time.sleep(0.5)
        self.shot("recorder")
        kept = self.state("xic")
        if [kept.get(k) for k in ("clips", "clip-key", "clip-rate")] != ["on", "F9", "120"]:
            raise e2e.Failed(f"xic was set {kept}")
        self.leave()
        script = 'i=0; while :; do i=$((i+1)); printf "\\033[4%dm\\033[2J\\033[H frame %d" $((i%8)) $i; sleep 0.02; done'
        game = ["foot", "--fullscreen", "--app-id=gamescope", "--title=Test: a/game", "sh", "-c", script]
        played = subprocess.Popen(game, env=self.env, stderr=subprocess.DEVNULL)
        try:
            time.sleep(6)
            e2e.until("the recorder", self.recorders)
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

    def heard(self):
        """Only by name, with XLIP_REMOTE the socket of a sound server: a game
        that plays a quiet tone is recorded with its own sound alone."""
        tone = f"{os.environ['HOME']}/tone.wav"
        make = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "sine=f=440:d=20:r=48000"]
        subprocess.run([*make, "-af", "volume=0.05", "-ac", "2", tone], check=True)
        told = [("clip-sound", "game"), ("clips", "on"), ("clip-key", "F9")]
        for name, value in told:
            subprocess.run([self.xic, "set", name, value], env=self.env, check=True)
        script = f'pw-play {tone} & while :; do date +%N; sleep 0.016; done'
        game = ["foot", "--fullscreen", "--app-id=gamescope", "--title=Heard", "sh", "-c", script]
        before = set(glob.glob(f"{self.folder}/*.mp4"))
        played = subprocess.Popen(game, env=self.env, stderr=subprocess.DEVNULL)
        try:
            time.sleep(4)
            pid = e2e.until("the recorder", self.recorders)[0]
            was = threads(pid)
            time.sleep(6)
            now = threads(pid)
            for name, ticks in now.items():
                share = (ticks - was.get(name, 0)) / os.sysconf("SC_CLK_TCK") / 6 * 100
                print(f"      {name}: {share:.1f}% of a CPU")
            self.keys.tap(F9)
            new = e2e.until("a clip", lambda: set(glob.glob(f"{self.folder}/*.mp4")) - before, 8).pop()
        finally:
            played.terminate()
            played.wait(5)
        ask = ["ffprobe", "-v", "error", "-show_entries"]
        ask += ["stream=codec_name,duration:stream_tags=handler_name", "-of", "csv=p=0", new]
        print(subprocess.run(ask, capture_output=True, text=True).stdout)
        ask = ["ffmpeg", "-nostdin", "-hide_banner", "-i", new, "-map", "0:a:0", "-af", "volumedetect,silencedetect=n=-60dB:d=0.02", "-f", "null", "-"]
        said = subprocess.run(ask, capture_output=True, text=True).stderr
        print("\n".join(line for line in said.splitlines() if "_volume" in line or "silence_" in line))
        if [codec for codec, _ in streams(new)] != ["h264", "pcm_s16le"]:
            raise e2e.Failed(f"the clip has {streams(new)}")
        self.session.done("a game was recorded with its own sound")

    def recorded_sound(self):
        """Only by name, as `heard`: a quiet tone recorded for as long as its
        pictures, in a file made while it grew."""
        tone = f"{os.environ['HOME']}/tone.wav"
        make = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "sine=f=440:d=20:r=48000"]
        subprocess.run([*make, "-af", "volume=0.05", "-ac", "2", tone], check=True)
        for name, value in [("clip-sound", "game"), ("record-key", "F10")]:
            subprocess.run([self.xic, "set", name, value], env=self.env, check=True)
        script = f"pw-play {tone} & sleep 30"
        played = subprocess.Popen(["foot", "--fullscreen", "--app-id=gamescope", "--title=Heard", "sh", "-c", script], env=self.env, stderr=subprocess.DEVNULL)
        try:
            time.sleep(2)
            self.pick_the_window("asked")
            made, _ = self.recorded(lambda: self.keys.tap(F10), 6)
        finally:
            played.terminate()
            played.wait(5)
        ask = ["ffprobe", "-v", "error", "-show_entries", "stream=codec_name,duration:stream_disposition=default:stream_tags=handler_name", "-of", "csv=p=0", made]
        print(subprocess.run(ask, capture_output=True, text=True).stdout)
        ask = ["ffmpeg", "-nostdin", "-hide_banner", "-i", made, "-map", "0:a:0", "-af", "volumedetect,silencedetect=n=-60dB:d=0.02", "-f", "null", "-"]
        said = subprocess.run(ask, capture_output=True, text=True).stderr
        print("\n".join(line for line in said.splitlines() if "_volume" in line or "silence_" in line))
        if [codec for codec, _ in streams(made)] != ["h264", "pcm_s16le"]:
            raise e2e.Failed(f"the recording has {streams(made)}")
        self.session.done("a game was recorded with its sound")

    def alone(self):
        """Only by name, as `heard`: the quiet tones of two programs kept with no
        game, saved by their own key, then recorded with nothing seen, each on
        a track of its own, and put under a video."""
        folder = f"{os.environ['HOME']}/Music/Recordings"
        sounds = lambda: set(glob.glob(f"{folder}/*.m4a"))
        quiet = f"{os.environ['HOME']}/tone.wav"
        make = ["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "sine=f=440:d=40:r=48000"]
        subprocess.run([*make, "-af", "volume=0.05", "-ac", "2", quiet], check=True)
        shrill = quiet.replace("tone", "high")
        make[-1] = make[-1].replace("440", "2200")
        subprocess.run([*make, "-af", "volume=0.05", "-ac", "2", shrill], check=True)
        subprocess.run([self.xic, "set", "record-key", "F10"], env=self.env, check=True)

        def play(name, path):
            named = f"{{ node.name={name} application.name={name} }}"
            return subprocess.Popen(["pw-play", "-P", named, path], env=self.env, stderr=subprocess.DEVNULL)

        playing = [play("Low", quiet), play("High", shrill)]
        try:
            self.open()
            self.settings()
            self.click(SOUND_KEY)
            self.keys.tap(F8)
            time.sleep(1)
            self.shot("only-sound")
            kept = self.state("xic")
            if [kept.get(k) for k in ("sound-clips", "sound-key")] != ["on", "F8"]:
                raise e2e.Failed(f"xic was set {kept}")
            self.leave()
            e2e.until("the keeper", lambda: self.recorders("sound"), 5)
            time.sleep(3)
            self.keys.tap(F8)
            saved = e2e.until("the sound", sounds, 5)
            time.sleep(0.5)
            self.shot("sound-saved")
            self.apart(saved.pop(), 2.5)
            self.session.done("the last seconds of sound were saved with a key, and no game")

            self.keys.tap(F10)
            time.sleep(0.8)
            self.shot("pick-sound")
            was = sounds()
            for key in (RIGHT, RIGHT, e2e.ENTER):
                self.keys.tap(key)
            e2e.until("the recorder", lambda: self.recorders("sound record"), 5)
            time.sleep(3)
            self.shot("sound-dot")
            self.click(self.dot())
            e2e.until("the recorder to end", lambda: not self.recorders("sound record"), 5)
            e2e.until("the recording", lambda: sounds() - was, 5)
            self.apart((sounds() - was).pop(), 2.5)
            if glob.glob(f"{self.folder}/*.recording"):
                raise e2e.Failed("a video was made too")
            self.session.done("only sound was recorded until the dot was clicked, each program apart")
        finally:
            for played in playing:
                played.terminate()
                played.wait(5)
        # What was recorded last comes first: without one of the two programs.
        self.open()
        self.keys.tap(E)
        time.sleep(1)
        self.click(SECOND_PROGRAM)
        time.sleep(0.3)
        self.shot("programs")
        self.keys.tap(e2e.ENTER)
        made = e2e.until("a copy", lambda: glob.glob(f"{self.pasted}/*.mp3"), 20)[0]
        low, high = tone(made, 440, 1), tone(made, 2200, 1)
        if abs(low - high) < 20:
            raise e2e.Failed(f"with one program off are {low} dB at 440 hertz and {high} at 2200")
        self.session.done("one of the programs that were recorded was left out of a copy")
        self.leave()

        # The clip comes after the two that were recorded.
        self.open()
        self.keys.tap(RIGHT)
        self.keys.tap(RIGHT)
        self.keys.tap(E)
        time.sleep(0.8)
        self.click(ADD_MUSIC)
        time.sleep(0.6)
        self.shot("sounds-to-add")
        self.keys.tap(e2e.ENTER)
        time.sleep(1.5)
        self.shot("sound-added")
        self.leave()
        self.session.done("what was recorded can be put under a video")

    def apart(self, path, least):
        """A sound file that has both tones first, then each by itself."""
        self.long_enough(path, least)
        ask = ["ffprobe", "-v", "error", "-show_entries", "stream=codec_type:stream_disposition=default:stream_tags=handler_name", "-of", "json", path]
        tracks = json.loads(subprocess.run(ask, capture_output=True, text=True, check=True).stdout)["streams"]
        names = [track["tags"]["handler_name"] for track in tracks]
        on = [track["disposition"]["default"] for track in tracks]
        if names[:1] != ["All sound"] or sorted(names[1:]) != ["High", "Low"] or on != [1, 0, 0]:
            raise e2e.Failed(f"{path} has {names}, on {on}")
        for k, name in enumerate(names):
            low, high = tone(path, 440, 1, k), tone(path, 2200, 1, k)
            good = {"All sound": abs(low - high) < 3, "Low": low - high > 20, "High": high - low > 20}
            if not good[name]:
                raise e2e.Failed(f"on {name} are {low} dB at 440 hertz and {high} at 2200")

    def long_enough(self, path, least):
        """A sound file that has the tone for so long."""
        ask = ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path]
        length = float(subprocess.run(ask, capture_output=True, text=True).stdout)
        loud = tone(path, 440, length / 2)
        print(f"      {os.path.basename(path)}: {length:.2f} s, the tone at {loud:.0f} dB")
        if length < least or loud < -60:
            raise e2e.Failed(f"{path} lacks what was heard")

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

    def recorded(self, stop, seconds=4):
        """Waits while something is recorded, then ends that: the new file."""
        was = set(glob.glob(f"{self.folder}/*"))
        e2e.until("the recorder", lambda: self.recorders("record"), 5)
        time.sleep(seconds)
        stop()
        e2e.until("the recorder to end", lambda: not self.recorders("record"), 5)
        new = set(glob.glob(f"{self.folder}/*")) - was
        # What was there while it grew has its last name now.
        new = [p for p in new if not p.endswith(".recording")]
        if len(new) != 1:
            raise e2e.Failed(f"a recording made {new}")
        width, height, length, count = probe(new[0])
        print(f"      {os.path.basename(new[0])}: {width}x{height}, {length:.1f} s, {count} pictures, {streams(new[0])}")
        if length < seconds - 1:
            raise e2e.Failed("it is too short")
        # One that stays is written again, so that it can be cut anywhere.
        if count < length * 8:
            raise e2e.Failed(f"{count} pictures in {length:.1f} s")
        return new[0], (width, height)

    def record(self):
        """Anything: a monitor, an area, a window, and one cut short."""
        subprocess.run([self.xic, "set", "record-key", "F10"], env=self.env, check=True)
        time.sleep(0.5)
        end = lambda: self.keys.tap(F10)
        self.keys.tap(F10)
        time.sleep(0.8)
        self.shot("pick")
        self.keys.tap(e2e.ENTER)
        time.sleep(1)
        self.shot("dot")
        print(f"      with the dot: xiq takes {self.cpu():.1f}% of a CPU")
        _, whole = self.recorded(end)
        self.shot("ended")
        self.session.done("a screen was recorded")

        self.keys.tap(F10)
        time.sleep(0.5)
        self.keys.tap(RIGHT)
        self.keys.tap(e2e.ENTER)
        time.sleep(0.8)
        self.shot("area")
        self.drag((700, 400), (1101, 651), hold=0)
        _, part = self.recorded(lambda: self.click(self.dot()))
        if not (part[0] < whole[0] and part[1] < whole[1]):
            raise e2e.Failed(f"an area of {part}, the screen has {whole}")
        self.session.done("an area was recorded until the dot was clicked")

        others = [subprocess.Popen(["foot", f"--title={title}", "-o", f"colors-dark.background={ground}", "sh", "-c", "ls --color /usr/lib | head -200; sleep 60"], env=self.env, stderr=subprocess.DEVNULL) for title, ground in (("Notes", "10243c"), ("A long title that does not fit under its picture", "12301c"), ("Music", "3a2410"))]
        time.sleep(1.5)
        self.keys.tap(F10)
        time.sleep(0.8)
        self.shot("many")
        self.keys.tap(F10)
        for other in others:
            other.terminate()
            other.wait(5)
        time.sleep(1)
        self.keys.tap(F10)
        time.sleep(0.8)
        self.click(TILE)
        pid = e2e.until("the recorder", lambda: self.recorders("record"), 5)[0]
        time.sleep(4)
        os.kill(int(pid), 9)
        time.sleep(1)
        self.shot("killed")
        left = glob.glob(f"{self.folder}/*.recording")
        if len(left) != 1:
            raise e2e.Failed(f"a killed recorder left {left}")
        self.open()
        saved = left[0].replace(".recording", ".mp4")
        e2e.until("the recording to be there", lambda: os.path.exists(saved), 5)
        print(f"      cut short: {probe(saved)}")
        self.shot("rescued")
        self.session.done("a window was recorded, and is kept though the recorder was killed")

        self.settings()
        time.sleep(0.2)
        self.shot("recording-settings")
        self.click(RECORD_NOW)
        time.sleep(1.5)
        self.shot("pick-from-xlip")
        self.keys.tap(e2e.ENTER)
        self.recorded(lambda: self.click(self.dot()), 2)
        self.session.done("xlip had a screen recorded")

        subprocess.run([self.xic, "set", "clip-rate", "30"], env=self.env, check=True)
        script = 'while :; do date +%N; sleep 0.012; done'
        played = subprocess.Popen(["foot", "--fullscreen", "--app-id=gamescope", "--title=Played", "sh", "-c", script], env=self.env, stderr=subprocess.DEVNULL)
        try:
            time.sleep(2)
            self.pick_the_window("asked-in-a-game")
            time.sleep(1)
            self.shot("in-a-game")
            made, _ = self.recorded(end)
            # "Recording" went by itself, and what was saved is told.
            time.sleep(1)
            self.shot("saved-in-a-game")
        finally:
            played.terminate()
            played.wait(5)
        if "gamescope" not in os.path.basename(made).lower() and "played" not in os.path.basename(made).lower():
            raise e2e.Failed(f"{made} is not named after the game")
        _, _, length, count = probe(made)
        if not 25 < count / length < 32:
            raise e2e.Failed(f"30 pictures a second were asked for: {count} in {length:.1f} s")
        self.session.done("a game was recorded, with 30 pictures a second")

    def pick_the_window(self, shot):
        """The window in front, on the panel the record key opens."""
        self.keys.tap(F10)
        time.sleep(0.8)
        self.shot(shot)
        if self.recorders("record"):
            raise e2e.Failed("it was recorded without a question")
        for key in (DOWN, e2e.ENTER):
            self.keys.tap(key)

    def recorders(self, kind="clip"):
        """Those of this run, which xic starts apart from it: known by the
        home they were given."""
        ours = f"HOME={os.environ['HOME']}\0".encode()
        found = []
        for pid in subprocess.run(["pgrep", "-f", f"^xic-[a-z]+ {kind} "], capture_output=True, text=True).stdout.split():
            try:
                if ours in open(f"/proc/{pid}/environ", "rb").read():
                    found.append(pid)
            except OSError:
                pass
        return found

    def bar(self):
        found = subprocess.run(["pgrep", "-g", str(os.getpgrp()), "-x", "xiq"], capture_output=True, text=True)
        return next(iter(found.stdout.split()), None)


def drive(name, made, parts, prepare):
    """A session with a terminal in it, in which what `made` has runs those
    parts, or some that XLIP_PARTS names. `prepare` is given its home."""
    xic, run, keep, *_ = sys.argv[1:]
    runtime, home = os.environ["XDG_RUNTIME_DIR"], os.environ["HOME"]
    e2e.prepare(run)
    for tool in ("brightnessctl", "wpctl", "wlsunset", "pactl"):
        with open(f"{run}/bin/{tool}", "w") as out:
            out.write("#!/bin/sh\nexit 1\n")
        os.chmod(f"{run}/bin/{tool}", 0o755)
    with open(f"{run}/bin/xiq", "w") as out:
        out.write(f'#!/bin/sh\nexec "{XIQ}" "$@" 2>>"{keep}/xiq.log"\n')
    os.environ.pop("XDG_VIDEOS_DIR", None)
    os.environ.pop("XDG_MUSIC_DIR", None)
    os.environ["XDG_STATE_HOME"] = f"{home}/.local/state"
    if remote := os.environ.get("XLIP_REMOTE"):
        os.environ["PIPEWIRE_REMOTE"] = remote
    folder = f"{home}/Videos/Clips"
    ends = prepare(home)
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
        user = made(session, keys, keep, folder, xic)
        # Some of them alone, while one is worked on.
        for part in os.environ.get("XLIP_PARTS", "").split() or parts:
            getattr(user, part)()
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
        for program in ends or []:
            program.kill()
            program.wait(5)
    print(f"{name}: {f'FAIL {failed}' if failed else 'PASS'}, pictures in {keep}")
    sys.exit(1 if failed else 0)


def main():
    # "edits" stars a clip, which then lies before those "ways" looks at,
    # and "odd" leaves xic's window smaller, everything in another place.
    parts = ["ways", "check", "beside", "edits", "sound", "dragged", "zoom", "tools", "beats", "moved", "spoken", "several", "kept", "rules", "game", "record", "odd"]
    drive("xlip", Xlip, parts, lambda home: clips(f"{home}/Videos/Clips"))


if __name__ == "__main__":
    main()
