#!/usr/bin/env python3
"""The driver of scripts/rehearse.sh; run through e2e.sh in its place."""

import contextlib
import glob
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402

REPO = os.path.realpath(f"{os.path.dirname(os.path.abspath(__file__))}/../..")
# The auto-rotation may turn to another wallpaper meanwhile.
MOVING = {"wallpaper.json": {"current", "next_at", "monitors", "accent_picks"}}
BAD = re.compile(r"\[error\]|panicked|no saved xic settings|not saved|too old")
CTRL, L = 29, 38
# Said by a new xiq of what only the new xic has, and by no matching pair.
UNKNOWN = "unknown setting"


def version(program):
    done = subprocess.run([program, "--version"], capture_output=True, text=True, timeout=5)
    return done.stdout.strip()


def missing(before, now, at=""):
    """What of `before` is not in `now`, or is something else there."""
    if isinstance(before, dict) and isinstance(now, dict):
        return [m for k in before for m in missing(before[k], now.get(k), f"{at}/{k}")]
    same = before == now
    if isinstance(before, float) or isinstance(now, float):
        # xiq writes its scales and places in single precision.
        same = None not in (before, now) and abs(before - now) < 1e-4
    return [] if same else [f"{at}: {before!r} is now {now!r}"]


class Rehearsal:
    def __init__(self, new_xic, run, keep):
        self.new = {"xic": new_xic, "xiq": f"{REPO}/xiq/target/release/xiq"}
        self.run, self.keep = run, keep
        self.keys = e2e.Input(f"{os.environ['XDG_RUNTIME_DIR']}/kwin")
        self.home = os.environ["HOME"]
        self.bin = f"{self.home}/.local/bin"
        self.state = f"{self.home}/.local/state"
        self.runtime = os.environ["XDG_RUNTIME_DIR"]
        self.logins = 0
        self.last = time.monotonic()
        self.prepare()

    def program(self, name, body):
        os.makedirs(os.path.dirname(name), exist_ok=True)
        with open(name, "w") as out:
            out.write(f"#!/bin/sh\n{body}\n")
        os.chmod(name, 0o755)

    def prepare(self):
        old = os.environ["XIC_OLD"]
        os.makedirs(self.bin, exist_ok=True)
        self.old = {}
        for name in ("xic", "xiq"):
            shutil.copy(f"{old}/{name}", f"{self.run}/old-{name}")
            shutil.copy(f"{old}/{name}", f"{self.bin}/{name}")
            self.old[name] = version(f"{self.bin}/{name}")
        os.makedirs(f"{self.home}/.config", exist_ok=True)
        os.symlink(REPO, f"{self.home}/.config/fedup")
        self.scripts = f"{self.home}/.config/fedup/scripts"
        os.makedirs(self.state, exist_ok=True)
        shutil.copytree(os.environ["XIC_SETTINGS"], f"{self.state}/xiq")
        with open(f"{self.state}/xiq/session", "w") as out:
            out.write("xic\n")
        cache = f"{os.environ['XDG_CACHE_HOME']}/xic"
        os.makedirs(cache, exist_ok=True)
        for file in glob.glob(f"{os.environ['XIC_PIPELINES']}/pipelines-*.bin"):
            shutil.copy(file, cache)
        self.settings = self.read()

        stubs = f"{self.run}/stubs"
        for name in ("systemctl", "dbus-update-activation-environment", "niri-session"):
            self.program(f"{stubs}/{name}", f'echo "{name} $*" >>"{self.run}/ran"')
        # The bar asks these over and over.
        for name in ("brightnessctl", "wpctl", "wlsunset"):
            self.program(f"{stubs}/{name}", "exit 1")
        # A capability is a file beside; installing or copying loses it.
        self.program(f"{stubs}/sudo", f'[ "$1" = setcap ] && : >"{self.run}/cap"')
        self.program(f"{stubs}/getcap", f'[ ! -e "{self.run}/cap" ] || echo "$1 cap_sys_nice=ep"')
        # The session's xic is nested here; its bar is looked for as it is.
        self.program(
            f"{stubs}/pgrep",
            f'case $* in *" --backend tty"*) cat "{self.run}/xic.pid" 2>/dev/null ;;\n'
            f'*) exec /usr/bin/pgrep "$@" ;; esac',
        )
        given = " ".join(f'{n}) from="{p}" ;;' for n, p in self.new.items())
        self.program(
            f"{self.home}/.cargo/bin/cargo",
            f'[ "$1" = install ] || exit 0\n[ ! -e "{self.run}/no-$5" ] || exit 1\ncase $5 in {given} esac\n'
            f'cp "$from" "$7/bin/.$5.tmp" && mv -f "$7/bin/.$5.tmp" "$7/bin/$5"\n'
            f'[ "$5" != xic ] || rm -f "{self.run}/cap"',
        )
        # What the session script starts: the installed xic, nested instead of
        # on the terminal.
        self.program(
            f"{self.run}/nested-xic",
            f'[ "$1" = vt-restore ] && exit 0\necho $$ >"{self.run}/xic.pid"\n'
            f'WAYLAND_DISPLAY=kwin exec "{self.bin}/xic"',
        )
        self.env = dict(
            os.environ,
            PATH=f"{stubs}:{os.environ['PATH']}",
            XDG_STATE_HOME=self.state,
            XIC_BINARY=f"{self.run}/nested-xic",
            XIC_PORTAL="own",
            # Not the machine's logind, power or network.
            DBUS_SYSTEM_BUS_ADDRESS=f"unix:path={self.runtime}/none",
        )
        self.env.pop("XIC_XIQ", None)

    def ok(self, what):
        now = time.monotonic()
        print(f"rehearse: ok   {what} ({now - self.last:.1f} s)", flush=True)
        self.last = now

    def read(self):
        found = {}
        for path in glob.glob(f"{self.state}/xiq/*.json"):
            with open(path) as file:
                found[os.path.basename(path)] = json.load(file)
        return found

    def kept(self, when):
        """Every setting there was is still there, and the same."""
        now = self.read()
        lost = []
        for file, before in self.settings.items():
            if isinstance(before, dict):
                before = {k: v for k, v in before.items() if k not in MOVING.get(file, ())}
            lost += missing(before, now.get(file), file)
        if lost:
            raise e2e.Failed(f"settings changed {when}: " + "; ".join(lost[:5]))

    def ran(self):
        try:
            with open(f"{self.run}/ran") as file:
                return file.read()
        except FileNotFoundError:
            return ""

    def text(self):
        with open(self.log, errors="replace") as file:
            return file.read()

    def pid(self):
        try:
            with open(f"{self.run}/xic.pid") as file:
                return int(file.read())
        except (FileNotFoundError, ValueError):
            return None

    def script(self, name, *arguments):
        return subprocess.run(
            ["sh", f"{self.scripts}/{name}", *arguments],
            env=self.env, capture_output=True, text=True, timeout=30,
        )

    def start(self, soon=0):
        """What ~/.zprofile runs."""
        for name in glob.glob(f"{self.state}/xic/session-*"):
            os.remove(name)
        self.session = subprocess.Popen(
            ["sh", f"{self.scripts}/xic-session.sh"],
            env=dict(self.env, XIC_FAIL_SECONDS=str(soon)),
        )
        logs = f"{self.state}/xic/session-*.log"
        self.log = e2e.until("the session's log", lambda: glob.glob(logs))[0]

    def said(self, what, since=0):
        def check():
            if self.session.poll() is not None:
                raise e2e.Failed(f"the session ended before {what!r}")
            return what in self.text()[since:]

        e2e.until(repr(what), check)

    def login(self):
        self.start()
        self.said("clients can connect")
        self.bar(0)
        pair = f"{version(f'{self.bin}/xic')} with {version(f'{self.bin}/xiq')}"
        self.ok(f"{pair}: the bar is up")

    def lock(self):
        """Mod+Ctrl+L, which has xic start the installed xiq as its locker. xic
        covers itself from the start only on a terminal: not rehearsed."""
        since = len(self.text())
        self.keys.key(CTRL, True)
        self.keys.bind(L)
        self.keys.key(CTRL, False)
        self.said("locked\n", since)
        time.sleep(1)
        after = self.text()[since:]
        if "xiq lock:" in after or after.count("locked\n") != 1:
            raise e2e.Failed(f"the lock did not hold: {after}")
        self.ok("it locks")

    def bars(self):
        """The bar's processes (a supervisor too, if it has one) with the version
        its own binary says, replaced on disk or not. Not from the log: xic and
        xiq both write to it, a line in pieces, so their lines can mix."""
        found = {}
        for entry in glob.glob("/proc/[0-9]*"):
            try:
                with open(f"{entry}/cmdline", "rb") as file:
                    if file.read() != f"{self.bin}/xiq\0".encode():
                        continue
                found[int(entry[6:])] = version(f"{entry}/exe")
            except OSError:
                continue
        return found

    def bar(self, since):
        wanted = version(f"{self.bin}/xiq")
        e2e.until(f"a bar that is {wanted}", lambda: set(self.bars().values()) == {wanted})
        # Without the name after it, which is a piece of its own.
        self.said("compositor backend: ", since)
        e2e.until("the bar to answer", lambda: self.ask("xiq", "status").returncode == 0)

    def reach(self):
        socket = f"{self.runtime}/xic-wayland-0.sock"
        return dict(self.env, WAYLAND_DISPLAY="wayland-0", XIC_SOCKET=socket)

    def ask(self, name, *arguments):
        """A command to the running pair, from the installed one."""
        return subprocess.run(
            [f"{self.bin}/{name}", *arguments],
            env=self.reach(), capture_output=True, text=True, timeout=10,
        )

    def use(self, when):
        """Has xiq write each file it can be asked to, there and back."""
        accent = self.settings["theme.json"]["accent"][:7]
        for command in (
            "night toggle", "night toggle", "dock toggle", "dock toggle",
            "accent #112233", f"accent {accent}", "wallpaper auto toggle",
            "wallpaper auto toggle",
        ):
            done = self.ask("xiq", *command.split())
            if done.returncode:
                raise e2e.Failed(f"xiq {command}: {done.stderr or done.stdout}")
            # Past what xiq waits before it writes.
            time.sleep(0.6)
        for command in ("set", "dump"):
            done = self.ask("xic", command)
            if done.returncode or not done.stdout:
                raise e2e.Failed(f"xic {command}: {done.stderr}")
        self.kept(when)
        self.ok(f"{when}: settings used, all kept")

    def end(self, mixed=False):
        """A clean quit, as Ctrl+Alt+Backspace is; the log is looked through."""
        os.kill(self.pid(), signal.SIGTERM)
        self.session.wait(15)
        os.remove(f"{self.run}/xic.pid")
        self.logins += 1
        shutil.copy(self.log, f"{self.keep}/login-{self.logins}.log")
        text = self.text()
        bad = [line for line in text.splitlines() if BAD.search(line) or (UNKNOWN in line and not mixed)]
        if bad:
            raise e2e.Failed(f"login {self.logins} logged: {bad[0]}")
        for line in sorted({l for l in text.splitlines() if "[warn]" in l}):
            print(f"rehearse:      login {self.logins} warned: {line[:200]}")
        if "ended with status 0" not in text or "niri-session" in self.ran():
            raise e2e.Failed(f"login {self.logins} did not end cleanly")

    def install(self, name):
        """fedup's hook: the condition, then the install."""
        hook = "install-built.sh"
        if self.script(hook, name, "--check").returncode == 0:
            raise e2e.Failed(f"no install of {name} is asked for")
        done = self.script(hook, name)
        if done.returncode or self.script(hook, name, "--check").returncode:
            raise e2e.Failed(f"installing {name}: {done.stderr}")
        if "cannot tell" in done.stderr:
            raise e2e.Failed(f"the session's programs are not known: {done.stderr}")

    def expect(self, pair, suffix=""):
        for name, wanted in pair.items():
            got = version(f"{self.bin}/{name}{suffix}")
            if got != wanted:
                raise e2e.Failed(f"{name}{suffix} is {got}, not {wanted}")

    def place(self, xic, xiq):
        for name, source in (("xic", xic), ("xiq", xiq)):
            shutil.copy(source, f"{self.bin}/.{name}")
            os.replace(f"{self.bin}/.{name}", f"{self.bin}/{name}")

    def rehearse(self):
        new = {name: version(path) for name, path in self.new.items()}
        if new == self.old:
            raise e2e.Failed(f"{new} is what is installed already")
        # The update, while the old session runs.
        self.login()
        self.use("the old pair")
        running, bars, mark = self.pid(), self.bars(), self.ran()
        self.install("xiq")
        self.install("xic")
        self.expect(new)
        self.expect(self.old, ".before")
        time.sleep(1)
        os.kill(running, 0)
        if self.pid() != running or self.bars() != bars:
            raise e2e.Failed("the install restarted xic or the bar")
        if self.ran() != mark:
            raise e2e.Failed(f"the install ran {self.ran()[len(mark):]!r}")
        self.ok("both installed; the running session went on untouched")
        # A bar that ends is started anew, from the new file.
        since = len(self.text())
        self.end_bar()
        self.bar(since)
        self.use("the new bar in the old session")
        self.lock()
        self.end(mixed=True)

        # The one restart.
        self.login()
        self.expect_night_light()
        self.use("the new pair")
        self.end()
        self.login()
        self.use("the new pair again")
        self.lock()
        self.end()

        # xic installed, xiq not.
        self.place(self.new["xic"], f"{self.run}/old-xiq")
        self.login()
        self.use("the new xic with the old xiq")
        self.lock()
        self.end()

        self.way_back(new)

    def expect_night_light(self):
        """What only the new pair does: xiq hands xic its settings."""
        listed = self.ask("xic", "set").stdout
        if "night-temperature" not in listed:
            raise e2e.Failed(f"the new xic lists no night light: {listed}")
        kelvin = str(self.settings["nightlight.json"]["temp"])
        e2e.until(
            "xic to have the saved night light",
            lambda: re.search(rf"night-temperature\W+{kelvin}\b", self.ask("xic", "set").stdout),
        )
        self.ok(f"the saved night light ({kelvin} K) reached xic")

    def end_bar(self):
        for pid in self.bars():
            # A supervisor and its bar end each other.
            with contextlib.suppress(ProcessLookupError):
                os.kill(pid, signal.SIGTERM)

    def way_back(self, new):
        self.place(self.new["xic"], self.new["xiq"])
        # A new xic that does not start.
        self.program(f"{self.bin}/.xic", "exit 1")
        os.replace(f"{self.bin}/.xic", f"{self.bin}/xic")
        self.start(soon=10)
        self.session.wait(15)
        if "niri-session -l" not in self.ran():
            raise e2e.Failed("a xic that does not start did not give way to niri")
        os.remove(f"{self.run}/xic.pid")
        os.remove(f"{self.run}/ran")
        self.ok("a xic that does not start gives way to niri")
        done = subprocess.run(
            ["env", "-i", f"HOME={self.home}", f"PATH={self.env['PATH']}", "TERM=linux",
             "sh", f"{self.scripts}/xic-back.sh"],
            capture_output=True, text=True, timeout=30,
        )
        if done.returncode:
            raise e2e.Failed(f"xic-back.sh: {done.stderr}")
        self.expect(self.old)
        for name in new:
            if self.script("install-built.sh", name, "--check").returncode:
                raise e2e.Failed(f"the next sync would bring the new {name} straight back")
        self.ok("xic-back.sh put the old pair back, with no display, and a sync leaves it")
        self.login()
        self.use("the old pair after the new one")
        self.lock()
        self.end()
        self.half_installed()

    def half_installed(self):
        """A sync that got only xiq in, gone back from: the next one leaves both."""
        for note in ("tried", "gone-back-from"):
            os.remove(f"{self.state}/xic/{note}")
        failing = f"{self.run}/no-xic"
        open(failing, "w").close()
        self.install("xiq")
        if self.script("install-built.sh", "xic").returncode == 0:
            raise e2e.Failed("the build made to fail did not")
        if self.script("install-built.sh", "xic", "--check").returncode == 0:
            raise e2e.Failed("a sync would not try the failed build again")
        os.remove(failing)
        done = self.script("xic-back.sh")
        if done.returncode:
            raise e2e.Failed(f"xic-back.sh: {done.stderr}")
        self.expect(self.old)
        for name in self.new:
            if self.script("install-built.sh", name, "--check").returncode:
                raise e2e.Failed(f"a sync would bring {name} back after half an install")
        # What a fix to one of them comes to.
        with open(f"{self.state}/xic/gone-back-from") as file:
            held = file.read().splitlines()
        with open(f"{self.state}/xic/gone-back-from", "w") as file:
            file.write(f"xic 000000000000\n{held[1]}\n")
        for name in self.new:
            if self.script("install-built.sh", name, "--check").returncode == 0:
                raise e2e.Failed(f"a fix to xic would not bring {name}")
        self.ok("a failed build is tried again; gone back from half an install, a sync "
                "leaves both; a fix to one brings both")


def main():
    xic, run, keep = sys.argv[1:4]
    for old in glob.glob(f"{keep}/login-*.log"):
        os.remove(old)
    env = dict(os.environ, KWIN_WAYLAND_NO_PERMISSION_CHECKS="1")
    command = "kwin_wayland --virtual --width 1920 --height 1080 --no-lockscreen"
    command += " --no-global-shortcuts --socket kwin"
    with open(f"{keep}/kwin.log", "w") as log:
        kwin = subprocess.Popen(command.split(), env=env, stdout=log, stderr=log)
    failed, rehearsal = False, None
    try:
        e2e.until("KWin's socket", lambda: os.path.exists(f"{os.environ['XDG_RUNTIME_DIR']}/kwin"))
        rehearsal = Rehearsal(xic, run, keep)
        rehearsal.rehearse()
    except (e2e.Failed, OSError, subprocess.TimeoutExpired) as error:
        failed = True
        print(f"rehearse: FAIL {error}", flush=True)
        log = getattr(rehearsal, "log", None)
        if log and os.path.exists(log):
            shutil.copy(log, f"{keep}/login-failed.log")
    finally:
        kwin.kill()
        kwin.wait(5)
    print(f"rehearse: {'FAIL' if failed else 'PASS'}, logs in {keep}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
