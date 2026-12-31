#!/usr/bin/env python3
"""The driver of scripts/e2e.sh; run by it, inside a session bus of its own."""

import fcntl
import glob
import os
import re
import shutil
import signal
import socket
import stat
import struct
import subprocess
import sys
import threading
import time

from gi.repository import Gio, GLib

LOGO, ENTER, H, Q, SPACE, LEFT_BUTTON = 125, 28, 35, 16, 57, 0x110
SHIFT, PRINT = 42, 99
# The evdev codes of the letters typed.
KEYS = {"t": 20, "a": 30, "b": 48, "c": 46, " ": SPACE, "\n": ENTER}
COLOURS = {"ghostty": (0x20, 0x60, 0x80), "foot": (0x80, 0x20, 0x60)}
# Fewer pixels of a terminal's colour than this is no window.
WINDOW = 60_000
# Pixels of its red gear that show glxgears is drawn.
GEAR = 3_000


class Failed(Exception):
    pass


def until(what, check, seconds=20.0):
    deadline = time.monotonic() + seconds
    while True:
        found = check()
        if found:
            return found
        if time.monotonic() > deadline:
            raise Failed(f"timed out waiting for {what}")
        time.sleep(0.1)


def pictures(folder):
    """The PNGs in a folder that are written to their end."""
    found = []
    for path in glob.glob(f"{folder}/*.png"):
        with open(path, "rb") as picture:
            data = picture.read()
        if data.endswith(b"IEND\xaeB`\x82"):
            found.append(path)
    return found


class Input:
    """A Wayland client of KWin that only fakes input."""

    def __init__(self, path):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(5)
        self.socket.connect(path)
        self.received = b""
        self.send(1, 1, struct.pack("I", 2))  # get_registry
        names = {}
        for object_id, opcode, body in self.roundtrip():
            if object_id == 2 and opcode == 0:
                name, length = struct.unpack_from("II", body)
                names[body[8 : 8 + length - 1].decode()] = name
        interface = "org_kde_kwin_fake_input"
        if interface not in names:
            raise Failed("KWin offers no fake input")
        bind = struct.pack("I", names[interface]) + string(interface)
        # Ids come in order: 3 is the roundtrip's callback, used again.
        self.fake = 4
        self.send(2, 0, bind + struct.pack("II", 4, self.fake))
        self.send(self.fake, 0, string("xic e2e") + string("test"))
        self.roundtrip()

    def send(self, object_id, opcode, body=b""):
        header = struct.pack("II", object_id, (8 + len(body)) << 16 | opcode)
        self.socket.sendall(header + body)

    def roundtrip(self):
        """Syncs on callback 3 and returns the events up to its answer."""
        self.send(1, 0, struct.pack("I", 3))
        events = []
        while True:
            while len(self.received) >= 8:
                object_id, word = struct.unpack_from("II", self.received)
                size, opcode = word >> 16, word & 0xFFFF
                if len(self.received) < size:
                    break
                body, self.received = self.received[8:size], self.received[size:]
                if object_id == 1 and opcode == 0:
                    raise Failed(f"KWin refused our input: {body[12:]!r}")
                events.append((object_id, opcode, body))
                if object_id == 1 and opcode == 1 and body == struct.pack("I", 3):
                    return events
            more = self.socket.recv(65536)
            if not more:
                raise Failed("KWin hung up on our input")
            self.received += more

    def key(self, code, down):
        self.send(self.fake, 10, struct.pack("II", code, down))
        self.roundtrip()
        time.sleep(0.02)

    def tap(self, code):
        self.key(code, 1)
        self.key(code, 0)

    def bind(self, code):
        """Mod and a key."""
        self.key(LOGO, 1)
        self.tap(code)
        self.key(LOGO, 0)

    def type(self, text):
        for char in text:
            self.tap(KEYS[char])

    def click(self, x, y):
        self.send(self.fake, 9, struct.pack("ii", x * 256, y * 256))
        self.send(self.fake, 2, struct.pack("II", LEFT_BUTTON, 1))
        self.send(self.fake, 2, struct.pack("II", LEFT_BUTTON, 0))
        self.roundtrip()


def string(text):
    data = text.encode() + b"\0"
    return struct.pack("I", len(data)) + data + b"\0" * (-len(data) % 4)


def screenshot():
    """The headless screen: width, height, stride and rows of RGBx bytes."""
    read, write = os.pipe()
    chunks = []

    def drain():
        with os.fdopen(read, "rb") as pipe:
            chunks.append(pipe.read())

    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    fds = Gio.UnixFDList()
    handle = fds.append(write)
    os.close(write)
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    reply, _ = bus.call_with_unix_fd_list_sync(
        "org.kde.KWin",
        "/org/kde/KWin/ScreenShot2",
        "org.kde.KWin.ScreenShot2",
        "CaptureWorkspace",
        GLib.Variant("(a{sv}h)", ({}, handle)),
        GLib.VariantType("(a{sv})"),
        Gio.DBusCallFlags.NONE,
        5000,
        fds,
        None,
    )
    del fds
    reader.join(5)
    if reader.is_alive() or not chunks:
        raise Failed("KWin's screenshot did not arrive")
    shape = reply.unpack()[0]
    data = chunks[0]
    # QImage's formats: 4 to 6 store blue first, 16 to 18 red first.
    if shape["format"] in (4, 5, 6):
        swapped = bytearray(data)
        swapped[0::4], swapped[2::4] = data[2::4], data[0::4]
        data = bytes(swapped)
    elif shape["format"] not in (16, 17, 18):
        raise Failed(f"a screenshot in an unknown format {shape['format']}")
    return shape["width"], shape["height"], shape["stride"], data


def count(shot, colour):
    """Pixels close to a colour."""
    width, height, stride, data = shot
    red, green, blue = colour
    found = 0
    # Every fourth pixel each way, counted sixteenfold.
    for y in range(0, height, 4):
        row = data[y * stride : y * stride + width * 4]
        for x in range(0, len(row), 16):
            r, g, b = row[x], row[x + 1], row[x + 2]
            if abs(r - red) < 12 and abs(g - green) < 12 and abs(b - blue) < 12:
                found += 16
    return found


def reddish(shot):
    """Pixels of glxgears' red gear, lit from any side."""
    width, height, stride, data = shot
    found = 0
    for y in range(0, height, 4):
        row = data[y * stride : y * stride + width * 4]
        for x in range(0, len(row), 16):
            r, g, b = row[x], row[x + 1], row[x + 2]
            if r > 70 and r > 3 * g and r > 3 * b:
                found += 16
    return found


def save(shot, path):
    width, height, stride, data = shot
    with open(path, "wb") as out:
        out.write(f"P6 {width} {height} 255\n".encode())
        for y in range(height):
            row = data[y * stride : y * stride + width * 4]
            rgb = bytearray(width * 3)
            rgb[0::3], rgb[1::3], rgb[2::3] = row[0::4], row[1::4], row[2::4]
            out.write(rgb)


def free_display():
    """An X display no server holds, by lock file or by socket."""
    sockets = open("/proc/net/unix").read().split()

    def free(n):
        path = f"/tmp/.X11-unix/X{n}"
        taken = os.path.lexists(f"/tmp/.X{n}-lock") or os.path.lexists(path)
        return not (taken or path in sockets or "@" + path in sockets)

    return next(n for n in range(33) if free(n))


def prepare(run):
    """Terminal colours, the shim that makes the second Mod+Return give foot,
    and `t NAME`, which notes the shell it runs in."""

    def write(path, text, mode=0o644):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as out:
            out.write(text)
        os.chmod(path, mode)

    hex_of = {name: "%02x%02x%02x" % c for name, c in COLOURS.items()}
    write(f"{run}/config/foot/foot.ini", f"[colors-dark]\nbackground={hex_of['foot']}\n")
    write(
        f"{run}/config/ghostty/config.ghostty",
        f"background = {hex_of['ghostty']}\nconfirm-close-surface = false\n",
    )
    real = shutil.which("ghostty")
    # xic starts foot when ghostty gives up at once.
    write(
        f"{run}/bin/ghostty",
        f'#!/bin/sh\nmkdir "{run}/ghostty-ran" 2>/dev/null || exit 1\nexec {real} "$@"\n',
        0o755,
    )
    # And ghostty when hyq does: never the user's own sessions.
    write(f"{run}/bin/hyq", "#!/bin/sh\nexit 1\n", 0o755)
    write(f"{run}/bin/t", f'#!/bin/sh\necho "$PPID" >"{run}/$1"\n', 0o755)
    # No bar is checked here: something that just stays stands in for xiq. It
    # has no terminal chosen, so that Mod+Return goes on to those above.
    write(f"{run}/bin/xiq", '#!/bin/sh\n[ "$1" != terminal ] || exit 1\nexec sleep 600\n', 0o755)


class Session:
    def __init__(self, xic, run, keep, renderer, keys):
        self.run, self.keep, self.renderer, self.keys = run, keep, renderer, keys
        self.started = self.last = time.monotonic()
        runtime = os.environ["XDG_RUNTIME_DIR"]
        for name in ("a", "b", "c"):
            if os.path.exists(f"{run}/{name}"):
                os.remove(f"{run}/{name}")
        shutil.rmtree(f"{run}/ghostty-ran", ignore_errors=True)
        for name in os.listdir(runtime):
            if name.startswith("wayland-"):
                os.remove(f"{runtime}/{name}")
        self.log = f"{keep}/xic-{renderer}.log"
        env = dict(os.environ, WAYLAND_DISPLAY="kwin", XIC_LOG="info")
        # Its socket is how the clipboard is read; a bus of our own is no session's.
        env["XIC_PORTAL"] = "own"
        env["PATH"] = f"{run}/bin:{env['PATH']}"
        env["XIC_RENDERER"] = renderer
        env["XIC_XIQ"] = f"{run}/bin/xiq"
        with open(self.log, "w") as log:
            sink = log
            if os.environ.get("XIC_E2E_PIPE"):
                # Another writes the file, so that xic never waits for the disk.
                cat = subprocess.Popen(["cat"], stdin=subprocess.PIPE, stdout=log)
                fcntl.fcntl(cat.stdin, fcntl.F_SETPIPE_SZ, 1 << 20)
                sink = cat.stdin
            self.xic = subprocess.Popen([xic], env=env, stdout=sink, stderr=sink)
        until("xic's socket", lambda: self.alive() and os.path.exists(f"{runtime}/wayland-0"))

    def alive(self):
        if self.xic.poll() is not None:
            raise Failed(f"xic ended with {self.xic.returncode}")
        return True

    def done(self, what):
        now = time.monotonic()
        print(f"e2e: ok   {self.renderer}: {what} ({now - self.last:.1f} s)", flush=True)
        self.last = now

    def shows(self, terminal):
        return self.alive() and count(screenshot(), COLOURS[terminal]) >= WINDOW

    def note(self, name):
        """Types `t NAME` until the shell in the focused window runs it."""
        path = f"{self.run}/{name}"

        def typed():
            self.keys.type(f"t {name}\n")
            deadline = time.monotonic() + 2
            while time.monotonic() < deadline:
                if os.path.exists(path) and os.path.getsize(path):
                    return int(open(path).read())
                time.sleep(0.1)
            return None

        return until(f"typing to reach a shell ({name})", typed)

    def check(self):
        time.sleep(0.5)
        self.keys.click(960, 540)
        self.keys.bind(ENTER)
        until("ghostty on screen", lambda: self.shows("ghostty"), 30)
        self.done("Mod+Return opened ghostty")
        first = self.note("a")
        self.done("typing reached it")
        self.keys.bind(ENTER)
        until("foot on screen", lambda: self.shows("foot"), 30)
        self.done("Mod+Return opened foot")
        second = self.note("b")
        if second == first:
            raise Failed("the new window did not take the keyboard")
        self.done("typing reached foot")
        self.keys.bind(H)
        if self.note("c") != first:
            raise Failed("Mod+H did not move the focus to ghostty")
        self.done("Mod+H moved the focus")
        self.screenshot()
        until("the flash to end", lambda: all(self.shows(t) for t in COLOURS))
        save(screenshot(), f"{self.keep}/{self.renderer}-both.ppm")
        self.keys.bind(Q)
        until("the closed shell to end", lambda: not os.path.exists(f"/proc/{first}"))
        until(
            "ghostty to leave the screen",
            lambda: not self.shows("ghostty") and self.shows("foot"),
        )
        save(screenshot(), f"{self.keep}/{self.renderer}-closed.ppm")
        self.done("Mod+Q closed ghostty and foot stayed")
        log = open(self.log).read()
        if "[error]" in log:
            raise Failed("xic logged an error")
        if self.renderer == "vulkan" and "drawing on" not in log:
            raise Failed("xic did not draw with Vulkan")

    def screenshot(self):
        """Shift+Print saves the screen."""
        folder = f"{os.environ['HOME']}/Pictures/Screenshots"
        # The other renderer's is there already, and is not the same picture.
        before = set(pictures(folder))

        def saved():
            return [path for path in pictures(folder) if path not in before]

        self.keys.key(SHIFT, 1)
        self.keys.tap(PRINT)
        self.keys.key(SHIFT, 0)

        file = until("a screenshot to be saved", saved)[0]
        with open(file, "rb") as shot:
            if shot.read(8) != b"\x89PNG\r\n\x1a\n":
                raise Failed("the screenshot is no PNG")
        self.done("Shift+Print saved a screenshot")
        self.copied(file)

    def copied(self, file):
        """The same picture is on the clipboard."""
        runtime = os.environ["XDG_RUNTIME_DIR"]
        sockets = glob.glob(f"{runtime}/xic-*-portal/*")
        sockets = [s for s in sockets if stat.S_ISSOCK(os.stat(s).st_mode)]
        if len(sockets) != 1:
            raise Failed(f"not one capture socket: {sockets}")
        env = dict(os.environ, WAYLAND_DISPLAY=sockets[0])
        paste = ["wl-paste", "--no-newline", "--type", "image/png"]
        with open(file, "rb") as shot:
            picture = shot.read()

        def pasted():
            got = subprocess.run(paste, env=env, capture_output=True, timeout=5)
            return got.stdout == picture

        until("the screenshot to be on the clipboard", pasted)
        self.done("and put it on the clipboard")

    def x11(self):
        """glxgears through xic's satellite, and through one connected to
        KWin itself, for their frame rates."""
        found = re.search(r"DISPLAY=(:\d+)", open(self.log).read())
        if not found:
            raise Failed("xic serves no X11")

        def drawn():
            shot = screenshot()
            return self.alive() and reddish(shot) >= GEAR

        through = self.gears(found[1], drawn)
        self.done(f"glxgears maps through X11 ({through:.0f} FPS)")
        runtime = os.environ["XDG_RUNTIME_DIR"]
        display = free_display()
        env = dict(os.environ, WAYLAND_DISPLAY="kwin")
        with open(f"{self.keep}/satellite-direct.log", "w") as log:
            direct = subprocess.Popen(
                ["xwayland-satellite", f":{display}"], env=env, stdout=log, stderr=log
            )
        try:
            time.sleep(2)
            rate = self.gears(f":{display}", None)
        finally:
            direct.terminate()
            direct.wait(5)
        self.done(f"glxgears straight on KWin for comparison ({rate:.0f} FPS)")

    def gears(self, display, drawn):
        """The frame rate of glxgears over about ten seconds."""
        env = dict(os.environ, DISPLAY=display)
        path = f"{self.keep}/glxgears-{self.renderer}.log"
        with open(path, "w") as log:
            gears = subprocess.Popen(
                ["stdbuf", "-oL", "glxgears"], env=env, stdout=log, stderr=log
            )
        try:
            if drawn:
                until("glxgears on screen", drawn, 15)
                save(screenshot(), f"{self.keep}/{self.renderer}-gears.ppm")
            rates = until(
                "glxgears to report its rate",
                lambda: len(re.findall(r"= ([\d.]+) FPS", open(path).read())) >= 2
                and re.findall(r"= ([\d.]+) FPS", open(path).read()),
                20,
            )
        except Failed:
            # While they run: what did not show is gone with them.
            try:
                save(screenshot(), f"{self.keep}/{self.renderer}-gears-failed.ppm")
            except Exception:
                pass
            raise
        finally:
            gears.terminate()
            gears.wait(5)
        return float(rates[-1])

    def end(self):
        self.xic.send_signal(signal.SIGTERM)
        try:
            self.xic.wait(5)
        except subprocess.TimeoutExpired:
            self.xic.kill()
            self.xic.wait(5)


def main():
    xic, run, keep, *renderers = sys.argv[1:]
    runtime = os.environ["XDG_RUNTIME_DIR"]
    prepare(run)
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
    started = time.monotonic()
    try:
        until("KWin's socket", lambda: os.path.exists(f"{runtime}/kwin"))
        keys = Input(f"{runtime}/kwin")
        for renderer in renderers or ["vulkan", "cpu"]:
            session = None
            try:
                session = Session(xic, run, keep, renderer, keys)
                session.check()
                if renderer == "vulkan":
                    session.x11()
            except (Failed, OSError, GLib.Error) as error:
                failed = True
                print(f"e2e: FAIL {renderer}: {error}", flush=True)
                try:
                    save(screenshot(), f"{keep}/{renderer}-failed.ppm")
                except (Failed, OSError, GLib.Error):
                    pass
            finally:
                if session:
                    session.end()
    except (Failed, OSError, GLib.Error) as error:
        failed = True
        print(f"e2e: FAIL {error}", flush=True)
    finally:
        kwin.kill()
        kwin.wait(5)
    verdict = "FAIL" if failed else "PASS"
    print(f"e2e: {verdict} in {time.monotonic() - started:.0f} s, logs in {keep}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
