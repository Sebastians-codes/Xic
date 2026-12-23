#!/usr/bin/env python3
"""What xic's own capture costs a fullscreen game's pacing, nested: vkcube
and gamescope, each for a while alone, captured as often as xic shows
pictures, and alone again. The capturer is `xic-bench --capture`, which takes
the pictures through shared memory, so also reads them back from the GPU: more
than a recorder that gets dmabufs costs. Nested, xic composes the game; what
direct scanout does needs a real display. Run from xic/, builds first:
    cargo build --release --bin xic --bin xic-bench
    XIC_E2E_DRIVER=../probes/clip/nested.py XIC_E2E_DIR=DIR scripts/e2e.sh [vkcube] [gamescope]
"""
import glob, os, stat, subprocess, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../scripts"))
import e2e  # noqa: E402
import frames  # noqa: E402


class Clip(frames.Frames):
    def play(self, name):
        self.start(name)
        e2e.until(f"{name}'s picture",
                  lambda: self.running() and e2e.count(e2e.screenshot(), frames.GREY) >= e2e.WINDOW, 30)
        if not frames.GAMES[name][1]:
            self.keys.click(960, 540)
            self.fullscreen()
        e2e.until(f"{name} to be fullscreen", lambda: " fullscreen" in self.dump())
        time.sleep(2)
        self.phase(f"{name}-alone")
        found = [s for s in glob.glob(f"{os.environ['XDG_RUNTIME_DIR']}/xic-*-portal/*")
                 if stat.S_ISSOCK(os.stat(s).st_mode)]
        if len(found) != 1:
            raise e2e.Failed(f"not one capture socket: {found}")
        capturer = subprocess.Popen(
            [os.path.join(os.path.dirname(self.binary), "xic-bench"), "--capture", str(int(frames.SECONDS) + 1)],
            env=dict(os.environ, WAYLAND_DISPLAY=found[0]), stdout=subprocess.PIPE, text=True)
        time.sleep(0.5)
        self.phase(f"{name}-captured")
        print(f"{name}: {capturer.communicate(timeout=10)[0].strip()}", flush=True)
        self.phase(f"{name}-alone-again")
        self.stop()


frames.Frames = Clip
frames.main()
