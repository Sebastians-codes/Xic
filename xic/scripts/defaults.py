#!/usr/bin/env python3
"""The driver of scripts/defaults.sh; run through e2e.sh in its place."""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import xlip  # noqa: E402
from shortcuts import on  # noqa: E402

e2e.KEYS.update(n=49, i=23, r=19)
# On the settings, as xiq's settings_preview draws them: the page in the
# sidebar, and the buttons of two of its rows.
PAGE, TERMINAL, FILES = on(95, 425), on(860, 100), on(860, 282)
ROW = 48
APPS = {
    "first": ("First", "Categories=TerminalEmulator;"),
    "second": ("Second", "Categories=TerminalEmulator;\nX-TerminalArgExec=--run"),
    "folders": ("Folders", "Categories=FileManager;"),
    "others": ("Others", "Categories=FileManager;"),
    "monitor": ("Monitor", "Terminal=true"),
}
MIME = "[Default Applications]\ntext/plain=mine.desktop\n"


def prepare(home):
    """No apps but these. Each notes how it was started."""
    data = os.environ["XDG_DATA_HOME"] = f"{home}/.local/share"
    os.environ["XDG_DATA_DIRS"] = f"{home}/none"
    os.makedirs(f"{data}/applications")
    for name, (title, more) in APPS.items():
        with open(f"{home}/{name}", "w") as out:
            out.write(f'#!/bin/sh\necho "$* TERMINAL=$TERMINAL" >"{home}/ran-{name}"\n')
        os.chmod(f"{home}/{name}", 0o755)
        with open(f"{data}/applications/{name}.desktop", "w") as out:
            out.write(f"[Desktop Entry]\nType=Application\nName={title}\nExec={home}/{name}\n{more}\n")
    with open(f"{os.environ['XDG_CONFIG_HOME']}/mimeapps.list", "w") as out:
        out.write(MIME)


class User(xlip.Xlip):
    def kept(self, name, text):
        path = f"{os.environ['XDG_CONFIG_HOME']}/{name}"
        e2e.until(f"{name} to be {text!r}", lambda: os.path.exists(path) and open(path).read() == text, 5)

    def ran(self, name, how):
        path = f"{os.environ['HOME']}/ran-{name}"
        e2e.until(f"{name} to be started", lambda: os.path.exists(path) and os.path.getsize(path), 5)
        said = open(path).read().strip()
        if said != how:
            raise e2e.Failed(f"{name} was started as {said!r}")

    def choose(self, button, nth, name):
        self.click(button)
        time.sleep(0.5)
        self.shot(f"{name}-list")
        self.click((button[0] - 300, button[1] + ROW * (nth + 1)))
        time.sleep(0.5)
        self.shot(f"{name}-chosen")

    def chosen(self):
        self.ask("settings")
        time.sleep(0.8)
        self.click(PAGE)
        time.sleep(0.6)
        self.shot("page")
        self.choose(TERMINAL, 1, "terminal")
        self.kept("xdg-terminals.list", "second.desktop\n")
        self.choose(FILES, 1, "files")
        self.kept("mimeapps.list", MIME + "inode/directory=others.desktop\n")
        self.keys.tap(xlip.ESCAPE)
        time.sleep(0.6)
        self.session.done("a terminal and a file manager were chosen")

    def used(self):
        home = os.environ["HOME"]
        self.keys.bind(e2e.ENTER)
        self.ran("second", f"TERMINAL={home}/second")
        os.remove(f"{home}/ran-second")
        self.session.done("Mod+Return opened that terminal")
        self.ask("launcher", "open")
        time.sleep(0.8)
        self.keys.type("monitor")
        time.sleep(0.4)
        self.shot("launcher")
        self.keys.tap(e2e.ENTER)
        self.ran("second", f"--run {home}/monitor TERMINAL={home}/second")
        self.session.done("an app that needs a terminal ran in it")


if __name__ == "__main__":
    xlip.drive("defaults", User, ["chosen", "used"], prepare)
