#!/usr/bin/env python3
"""The driver of scripts/soak.sh; run through e2e.sh in its place."""

import csv
import glob
import os
import random
import re
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import soak_judge  # noqa: E402

from gi.repository import GLib  # noqa: E402

SHIFT, F, L, TAB = 42, 33, 38, 15
# `Mod+1` to `Mod+5`.
WORKSPACES = {n: n + 1 for n in range(1, 6)}
# Where what stays open lives; the churn has the fifth to itself.
CHURN = 5
# How often one of what stays open is closed and opened anew.
RENEW = 20 * 60
PACE_SECONDS = 5
PACE = re.compile(
    r"(\d+) shown at ([\d.]+) fps, (\d+) discarded; gaps median ([\d.]+) ms, "
    r"p95 ([\d.]+) ms, widest ([\d.]+) ms, (\d+) late"
)
PACE_COLUMNS = (
    "pace_shown",
    "pace_fps",
    "pace_discarded",
    "pace_median_ms",
    "pace_p95_ms",
    "pace_widest_ms",
    "pace_late",
)
COLUMNS = (
    "seconds",
    "phase",
    "private_mib",
    "rss_mib",
    "fds",
    "threads",
    "gpu_mib",
    "dump_ms",
    "clients",
    "toplevels",
    "errors",
    "warns",
    "died",
    "x11_ends",
) + PACE_COLUMNS

PAGE = """<!doctype html><title>soak</title><body style="margin:0;background:#000">
<video src="video.webm" autoplay loop muted style="width:100vw;height:100vh"></video>
"""


class Soak(e2e.Session):
    def __init__(self, xic, run, keep, keys):
        super().__init__(xic, run, keep, "vulkan", keys)
        self.binary = xic
        self.bench = os.path.join(os.path.dirname(xic), "xic-bench")
        self.begun = time.monotonic()
        self.died = 0
        self.stays = {}
        self.churned = []
        self.random = random.Random(1)
        os.makedirs(f"{keep}/clients", exist_ok=True)
        self.csv = open(f"{keep}/soak.csv", "w", newline="")
        self.rows = csv.DictWriter(self.csv, COLUMNS)
        self.rows.writeheader()
        e2e.until("xic to serve X11", lambda: self.alive() and self.x11())

    def x11(self):
        """The display X11 programs are to use now."""
        with open(self.log, errors="replace") as log:
            found = re.findall(r"DISPLAY=(:\d+)", log.read())
        return found[-1] if found else None

    # Clients.

    def spawn(self, name, command, extra=None):
        env = dict(os.environ, WAYLAND_DISPLAY="wayland-0", DISPLAY=self.x11())
        env.update(extra or {})
        with open(f"{self.keep}/clients/{name}.log", "w") as log:
            return subprocess.Popen(
                command, env=env, stdout=log, stderr=log, start_new_session=True
            )

    def stop(self, process):
        for signalled in (signal.SIGTERM, signal.SIGKILL):
            try:
                os.killpg(process.pid, signalled)
            except ProcessLookupError:
                pass
            try:
                process.wait(5)
                return
            except subprocess.TimeoutExpired:
                pass

    def workspace(self, number):
        self.keys.bind(WORKSPACES[number])

    def fullscreen(self):
        self.keys.key(e2e.LOGO, 1)
        self.keys.key(SHIFT, 1)
        self.keys.tap(F)
        self.keys.key(SHIFT, 0)
        self.keys.key(e2e.LOGO, 0)

    def dump(self):
        """xic's state and how long it took to say it, in milliseconds."""
        socket = f"{os.environ['XDG_RUNTIME_DIR']}/xic-wayland-0.sock"
        env = dict(os.environ, XIC_SOCKET=socket)
        asked = time.monotonic()
        try:
            done = subprocess.run(
                [self.binary, "dump"], env=env, capture_output=True, text=True, timeout=10
            )
        except subprocess.TimeoutExpired:
            raise e2e.Failed("xic did not answer in 10 s") from None
        return done.stdout, (time.monotonic() - asked) * 1000

    def toplevels(self):
        """Names every toplevel there is: its client and object."""
        found = set()
        for line in self.dump()[0].splitlines():
            client = re.match(r"client (\d+) ", line)
            if client:
                names = re.findall(r" xdg_toplevel@(\d+)", line)
                found.update((client[1], name) for name in names)
        return found

    def open(self, name, command, seconds=30.0, brief=False):
        """A client with a window, on the workspace shown; a `brief` one may
        be gone again before it is seen."""
        before = self.toplevels()
        process = self.spawn(name, command)

        def mapped():
            ended = process.poll()
            if ended is not None and not (brief and ended == 0):
                raise e2e.Failed(f"{name} ended with {ended}")
            return self.alive() and (ended == 0 or self.toplevels() - before)

        e2e.until(f"{name}'s window", mapped, seconds)
        return process

    def brave(self):
        browser = shutil.which("brave-origin") or shutil.which("brave")
        profile = f"{self.keep}/brave"
        flags = [
            f"--user-data-dir={profile}",
            f"--disk-cache-dir={profile}/cache",
            "--ozone-platform=wayland",
            "--autoplay-policy=no-user-gesture-required",
            "--password-store=basic",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
        ]
        return [browser, *flags, f"file://{self.run}/video.html"]

    def lasting(self, name):
        """Opens the client that stays under this name, on its workspace."""
        spam = "while :; do seq 1 5000; sleep 0.05; done"
        place, command, full = {
            "vkcube": (1, ["vkcube", "--wsi", "wayland"], True),
            "gamescope": (2, ["gamescope", "-f", "--", "vkcube", "--wsi", "xcb"], False),
            "video": (3, self.brave(), False),
            "spam": (4, ["foot", "sh", "-c", spam], False),
        }[name]
        self.workspace(place)
        self.stays[name] = self.open(name, command, seconds=60)
        if full:
            self.fullscreen()

    LASTING = ("vkcube", "gamescope", "video", "spam")

    def mend(self):
        """Opens again whatever of what stays has ended by itself."""
        for name, process in list(self.stays.items()):
            if process.poll() is not None:
                print(f"soak: {name} ended with {process.returncode}", flush=True)
                self.died += 1
                self.stop(process)
                self.lasting(name)

    def renew(self, name):
        self.stop(self.stays.pop(name))
        time.sleep(1)
        self.lasting(name)

    # The churn.

    def clear(self):
        for process in self.churned:
            self.stop(process)
        self.churned = []

    def short(self):
        """A window that goes by itself."""
        self.churned.append(self.open("short", ["foot", "sleep", "1"], brief=True))

    def toggled(self):
        """Fullscreen and back, and closed by its bind."""
        self.churned.append(self.open("toggled", ["foot", "sleep", "30"]))
        for _ in range(2):
            time.sleep(0.3)
            self.fullscreen()
        time.sleep(0.2)
        self.keys.bind(e2e.Q)

    def killed(self):
        """A client gone without a word, in the middle of drawing."""
        spam = "while :; do seq 1 2000; done"
        process = self.open("killed", ["foot", "sh", "-c", spam])
        time.sleep(self.random.uniform(0.1, 0.6))
        os.killpg(process.pid, signal.SIGKILL)
        process.wait(5)

    def cube(self):
        """A Vulkan window of either kind that ends after some frames."""
        wsi = self.random.choice(["wayland", "xcb"])
        command = ["vkcube", "--wsi", wsi, "--c", "90"]
        self.churned.append(self.open("cube", command, brief=True))
        if self.random.random() < 0.5:
            self.fullscreen()

    def moved(self):
        """Focus and columns moved about, and another workspace visited."""
        for _ in range(4):
            self.keys.bind(self.random.choice([e2e.H, L, F]))
            time.sleep(0.2)
        self.workspace(self.random.randrange(1, CHURN))
        time.sleep(1)
        self.workspace(CHURN)

    def churn(self, until):
        self.workspace(CHURN)
        actions = [self.short, self.toggled, self.killed, self.cube, self.moved]
        while time.monotonic() < until:
            self.alive()
            self.random.choice(actions)()
            time.sleep(0.5)
            self.churned = [p for p in self.churned if p.poll() is None]
            while len(self.churned) > 4:
                self.stop(self.churned.pop(0))
        self.clear()

    # Samples.

    def pace(self):
        """How a fresh window drawing 60 times a second is shown."""
        env = dict(os.environ, WAYLAND_DISPLAY="wayland-0")
        command = [self.bench, "--pace", "60", str(PACE_SECONDS)]
        try:
            done = subprocess.run(
                command, env=env, capture_output=True, text=True, timeout=PACE_SECONDS + 15
            )
        except subprocess.TimeoutExpired:
            return {"pace_shown": 0}
        found = PACE.search(done.stdout)
        if not found:
            print(f"soak: no pace: {done.stdout}{done.stderr}", flush=True)
            return {"pace_shown": 0}
        return dict(zip(PACE_COLUMNS, found.groups()))

    def sample(self, phase, watched):
        """A row: the pacing on workspace `watched`, then, all at rest, what
        xic holds."""
        self.workspace(watched)
        time.sleep(1)
        paced = self.pace()
        time.sleep(2)
        self.alive()
        pid = self.xic.pid
        with open(f"/proc/{pid}/smaps_rollup") as rollup:
            lines = rollup.read().splitlines()
        kib = lambda prefix: sum(int(l.split()[1]) for l in lines if l.startswith(prefix))
        with open(f"/proc/{pid}/status") as status:
            threads = re.search(r"Threads:\s+(\d+)", status.read())[1]
        text, took = self.dump()
        with open(self.log, errors="replace") as log:
            said = log.read()
        row = {
            "seconds": int(time.monotonic() - self.begun),
            "phase": phase,
            "private_mib": f"{kib('Private_') / 1024:.1f}",
            "rss_mib": f"{kib('Rss:') / 1024:.1f}",
            "fds": len(os.listdir(f"/proc/{pid}/fd")),
            "threads": threads,
            "gpu_mib": gpu_memory(pid),
            "dump_ms": f"{took:.0f}",
            "clients": len(re.findall(r"^client ", text, re.M)),
            "toplevels": text.count(" xdg_toplevel@"),
            "errors": said.count("[error]"),
            "warns": said.count("[warn]"),
            "died": self.died,
            "x11_ends": said.count("X11 ended"),
            **paced,
        }
        self.rows.writerow(row)
        self.csv.flush()
        print("soak: " + " ".join(f"{k}={v}" for k, v in row.items()), flush=True)

    # The run.

    def idle(self, phase):
        # An X11 client first, so that both idle samples have what it left.
        self.workspace(CHURN)
        warm = self.spawn("warm", ["vkcube", "--wsi", "xcb", "--c", "60"])
        try:
            warm.wait(30)
        finally:
            self.stop(warm)
        self.pace()
        time.sleep(5)
        self.sample(phase, CHURN)

    def soak(self, length, every):
        time.sleep(1)
        self.keys.click(960, 540)
        self.idle("idle-start")
        for name in self.LASTING:
            self.lasting(name)
        started = time.monotonic()
        renewed, samples = started, 0
        while time.monotonic() < started + length:
            self.churn(min(time.monotonic() + every, started + length))
            self.mend()
            if time.monotonic() - renewed > RENEW:
                self.renew(self.LASTING[(samples // 3) % len(self.LASTING)])
                renewed = time.monotonic()
            self.sample("load", 1 + samples % CHURN)
            samples += 1
            if samples % 10 == 1:
                e2e.save(e2e.screenshot(), f"{self.keep}/soak-{samples}.ppm")
        for name in list(self.stays):
            self.stop(self.stays.pop(name))
        time.sleep(10)
        self.idle("idle-end")

    def end(self):
        self.clear()
        for process in self.stays.values():
            self.stop(process)
        self.csv.close()
        super().end()
        if self.xic.returncode != 0:
            raise e2e.Failed(f"xic ended with {self.xic.returncode}")


def gpu_memory(pid):
    """MiB of the GPU's memory the process holds, as NVIDIA's tool says."""
    query = ["nvidia-smi", "--query-compute-apps=pid,used_memory", "--format=csv,noheader,nounits"]
    done = subprocess.run(query, capture_output=True, text=True, timeout=20)
    for line in done.stdout.splitlines():
        fields = [f.strip() for f in line.split(",")]
        if fields[0] == str(pid) and fields[1].isdigit():
            return fields[1]
    return ""


def video(run):
    command = "ffmpeg -v error -f lavfi -i testsrc2=size=1280x720:rate=60 -t 20"
    command += " -c:v libvpx -deadline realtime -cpu-used 8 -b:v 2M"
    subprocess.run([*command.split(), f"{run}/video.webm"], check=True, timeout=120)
    with open(f"{run}/video.html", "w") as page:
        page.write(PAGE)


def main():
    xic, run, keep = sys.argv[1:4]
    runtime = os.environ["XDG_RUNTIME_DIR"]
    length = float(os.environ["XIC_SOAK_SECONDS"])
    every = float(os.environ.get("XIC_SOAK_EVERY", "30"))
    limits = os.environ.get("XIC_SOAK_LIMITS", "")
    soak_judge.limits_of(limits)
    shutil.rmtree(f"{keep}/brave", ignore_errors=True)
    for old in glob.glob(f"{keep}/soak*"):
        os.remove(old)
    e2e.prepare(run)
    video(run)
    env = dict(
        os.environ,
        KWIN_WAYLAND_NO_PERMISSION_CHECKS="1",
        KWIN_SCREENSHOT_NO_PERMISSION_CHECKS="1",
    )
    command = "kwin_wayland --virtual --width 1920 --height 1080 --no-lockscreen"
    command += " --no-global-shortcuts --socket kwin"
    with open(f"{keep}/kwin.log", "w") as log:
        kwin = subprocess.Popen(command.split(), env=env, stdout=log, stderr=log)
    failed, session = False, None
    try:
        e2e.until("KWin's socket", lambda: os.path.exists(f"{runtime}/kwin"))
        session = Soak(xic, run, keep, e2e.Input(f"{runtime}/kwin"))
        session.soak(length, every)
    except (e2e.Failed, OSError, subprocess.SubprocessError, GLib.Error) as error:
        failed = True
        print(f"soak: FAIL {error}", flush=True)
        try:
            e2e.save(e2e.screenshot(), f"{keep}/soak-failed.ppm")
        except (e2e.Failed, OSError, GLib.Error):
            pass
    finally:
        try:
            if session:
                session.end()
        except (e2e.Failed, OSError) as error:
            failed = True
            print(f"soak: FAIL {error}", flush=True)
        kwin.kill()
        kwin.wait(5)
        shutil.rmtree(f"{keep}/brave", ignore_errors=True)
    if os.path.exists(f"{keep}/soak.csv"):
        failed |= soak_judge.main(f"{keep}/soak.csv", limits) != 0
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
