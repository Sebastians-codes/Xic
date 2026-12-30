#!/usr/bin/env python3
"""The driver of scripts/shortcuts.sh; run through e2e.sh in its place."""

import os
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e  # noqa: E402
import xlip  # noqa: E402

X, V, SLASH = 45, 47, 53
e2e.KEYS.update(o=24, u=22, h=35, m=50, d=32, e=18)
# The settings' top left on KWin's screen.
PANEL = (480, 194)


def on(x, y):
    """A place on them, as xiq's settings_preview draws them."""
    return PANEL[0] + x, PANEL[1] + y


# On the page of shortcuts, scrolled to its top.
CLOSE, ADD, RESET_ALL = on(330, 488), on(876, 87), on(760, 87)
# The first button under a new one that is asked about, with one line said.
USE_IT = on(290, 308)


class User(xlip.Xlip):
    def binds(self):
        """The changes that xiq keeps and sends xic, by their keys."""
        kept = self.state("xic").get("binds", "none")
        return dict(bind.split("=") for bind in kept.split()) if kept != "none" else {}

    def until_binds(self, what, binds):
        try:
            e2e.until(what, lambda: self.binds() == binds, 5)
        except e2e.Failed as late:
            raise e2e.Failed(f"{late}: {self.binds()}") from None

    def page(self, there=True):
        """The settings, on the page of shortcuts, where they open again once
        they were `there`."""
        self.ask("settings")
        time.sleep(0.8)
        if there:
            return
        self.keys.key(e2e.SHIFT, 1)
        self.keys.tap(SLASH)
        self.keys.key(e2e.SHIFT, 0)
        time.sleep(0.6)

    def leave_page(self):
        self.keys.tap(xlip.ESCAPE)
        time.sleep(0.6)

    def made(self):
        return f"{os.environ['HOME']}/made"

    def closes(self, key, other):
        """`key` with Mod closes a window, and `other` does not any more."""
        self.keys.bind(other)
        time.sleep(0.6)
        if not self.session.shows("foot"):
            raise e2e.Failed("the old key still closes a window")
        self.keys.bind(key)
        e2e.until("the window to be closed", lambda: not self.session.shows("foot"), 5)

    def terminal(self):
        with open(f"{self.keep}/foot.log", "a") as log:
            subprocess.Popen(["foot", "sleep", "60"], env=self.env, stderr=log)
        e2e.until("a terminal", lambda: self.session.shows("foot"))

    def moved(self):
        self.page(there=False)
        self.shot("page")
        self.click(CLOSE)
        self.shot("waits")
        self.keys.bind(X)
        self.until_binds("Close on Mod+X", {"Mod+X": "close", "Mod+Q": "none"})
        time.sleep(0.4)
        self.shot("moved")
        self.leave_page()
        self.closes(X, e2e.Q)
        self.session.done("Close got another key, and its old one is free")

    def started(self):
        self.terminal()
        self.page()
        self.click(ADD)
        self.keys.type("touch made")
        time.sleep(0.4)
        self.shot("typed")
        self.keys.tap(e2e.ENTER)
        time.sleep(0.3)
        # What that key does is not done: it is asked about.
        self.keys.bind(V)
        time.sleep(0.4)
        self.shot("asks")
        self.click(USE_IT)
        self.until_binds("the command on Mod+V", {"Mod+X": "close", "Mod+Q": "none", "Mod+V": "shell"})
        time.sleep(0.4)
        self.shot("added")
        self.leave_page()
        if os.path.exists(self.made()):
            raise e2e.Failed("the command ran before its key was pressed")
        self.keys.bind(V)
        e2e.until("the command to run", lambda: os.path.exists(self.made()), 5)
        self.session.done("a command got a key of xic's and ran by it")

    def again(self):
        """Another shell has them all."""
        os.remove(self.made())
        old = self.bar()
        os.kill(int(old), signal.SIGTERM)
        e2e.until("another shell", lambda: self.bar() not in (None, old), 15)
        time.sleep(1.5)
        self.keys.bind(V)
        e2e.until("the command to run again", lambda: os.path.exists(self.made()), 5)
        self.session.done("a new shell has the command still")

    def back(self):
        # A new shell opens them on their first page.
        self.page(there=False)
        self.click(RESET_ALL)
        self.shot("sure")
        self.click(RESET_ALL)
        self.until_binds("all to be put back", {})
        time.sleep(0.4)
        self.shot("back")
        self.leave_page()
        self.closes(e2e.Q, X)
        self.session.done("all was put back")


if __name__ == "__main__":
    xlip.drive("shortcuts", User, ["moved", "started", "again", "back"], lambda home: None)
