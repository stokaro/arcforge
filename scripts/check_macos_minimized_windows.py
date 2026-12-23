#!/usr/bin/env python3
"""Use ArcForge's menu bar while its archive windows are in the Dock (#969).

eframe draws only windows that can be seen. The menu bar stays usable without
one, so ArcForge has to run its commands anyway:

- Settings opens, and changes made there take effect. The archive window stays
  in the Dock, also when it is the second one.
- New Window opens a window, and the others stay in the Dock.
- Open brings the window back, because its panel belongs there.
- Quit ends ArcForge without showing a window that has nothing to ask. A window
  with unsaved changes comes back and asks (#968).

The check drives the application through its accessibility tree. Run it only in
a disposable virtual machine or on a CI runner:

  python3 scripts/check_macos_minimized_windows.py --app PATH/ArcForge.app --directory NEW_DIR
"""

import argparse
import json
import os
import subprocess
import sys
import time
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
WINDOWS = """
tell application "System Events" to tell (first process whose unix id is %d)
    set found to {}
    repeat with one in windows
        set minimized to false
        try
            set minimized to value of attribute "AXMinimized" of one
        end try
        set end of found to (name of one) & tab & minimized & tab & (count of sheets of one)
    end repeat
    set AppleScript's text item delimiters to linefeed
    return found as text
end tell
"""


class Failed(Exception):
    pass


class ArcForge:
    def __init__(self, app, directory):
        self.app, self.directory = app, directory
        self.home = directory / "home"
        self.home.mkdir()
        self.tool = directory / "use_macos_app"
        subprocess.run(["swiftc", HERE / "use_macos_app.swift", "-o", self.tool], check=True)
        self.pid = None

    def running(self):
        found = subprocess.run(["pgrep", "-f", f"^{self.app}/Contents/MacOS/arcforge"], capture_output=True, text=True)
        return [int(line) for line in found.stdout.split()]

    def open(self, *archives):
        log = self.directory / "arcforge.log"
        for archive in archives:
            subprocess.run([
                "open", "-a", self.app, "--stdout", log, "--stderr", log,
                "--env", f"ARCFORGE_PORTABLE_HOME={self.home}", archive,
            ], check=True)
            self.pid = eventually("ArcForge did not start", self.running)[0]
            eventually(f"{archive.name} did not open", lambda: self.window(archive.name))
            eventually(f"{archive.name} has no rows", lambda: self.shows(f"{archive.stem}.txt"))

    def use(self, *arguments):
        return subprocess.run([self.tool, str(self.pid), *arguments], capture_output=True, text=True)

    def menu(self, *names):
        last = []

        def chosen():
            last[:] = [self.use("menu", *names)]
            return last[0].returncode == 0

        eventually(lambda: f"{' > '.join(names)}: {last[0].stderr.strip()}", chosen, 10)

    def press(self, name):
        eventually(f"nothing to press is called {name}", lambda: self.use("press", name).returncode == 0, 10)

    def shows(self, text):
        return self.use("find", text).returncode == 0

    def windows(self):
        """Name, whether it is in the Dock, and its number of sheets."""
        answer = subprocess.run(["osascript", "-e", WINDOWS % self.pid], capture_output=True, text=True)
        rows = [line.split("\t") for line in answer.stdout.splitlines() if line.count("\t") == 2]
        return [(name, minimized == "true", int(sheets)) for name, minimized, sheets in rows]

    def window(self, name):
        return next((window for window in self.windows() if name in window[0]), None)

    def minimize(self, name):
        self.menu("Window", "Minimize")
        eventually(f"{name} did not go to the Dock", lambda: (self.window(name) or (0, False))[1])

    def minimize_all(self):
        for _ in range(10):
            if seen := [name for name, minimized, _ in self.windows() if not minimized]:
                self.minimize(seen[0])

    def stays_in_the_dock(self, name):
        time.sleep(1)
        if not (self.window(name) or (0, False))[1]:
            raise Failed(f"{name} left the Dock: {self.windows()}")

    def ends(self):
        eventually("ArcForge did not quit", lambda: self.pid not in self.running(), 15)

    def settings(self):
        path = next(self.home.rglob("settings.json"), None)
        return json.loads(path.read_text()) if path else {}


def eventually(problem, test, seconds=30):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if found := test():
            return found
        time.sleep(0.25)
    raise Failed(problem() if callable(problem) else problem)


def check(arcforge, archives, step):
    one, two = archives
    toggle, setting = "Show hidden items in Files", "show_hidden_files"

    with step("Settings of a window in the Dock"):
        arcforge.open(one)
        arcforge.minimize(one.name)
        arcforge.menu("ArcForge", "Settings…")
        eventually("Settings did not open", lambda: arcforge.shows(toggle))
        arcforge.stays_in_the_dock(one.name)
        arcforge.menu("File", "Close Archive")
        eventually("Settings did not close", lambda: not arcforge.shows(toggle))

    with step("New Window beside a window in the Dock"):
        before = len(arcforge.windows())
        arcforge.menu("File", "New Window")
        eventually("no window opened", lambda: len(arcforge.windows()) == before + 1)
        arcforge.stays_in_the_dock(one.name)

    with step("Settings of the second window"):
        arcforge.open(two)
        arcforge.minimize_all()
        arcforge.menu("ArcForge", "Settings…")
        eventually("Settings did not open", lambda: arcforge.shows(toggle))
        arcforge.stays_in_the_dock(two.name)
        old = arcforge.settings().get(setting, False)
        arcforge.press(toggle)
        eventually("the setting was not kept", lambda: arcforge.settings().get(setting, False) != old, 10)
        arcforge.stays_in_the_dock(two.name)
        arcforge.menu("File", "Close Archive")
        eventually("Settings did not close", lambda: not arcforge.shows(toggle))

    with step("Open brings the window back"):
        arcforge.minimize_all()
        arcforge.menu("File", "Open…")
        eventually("the window stayed in the Dock", lambda: not all(m for _, m, _ in arcforge.windows()), 10)
        eventually("no panel opened", lambda: arcforge.shows("Cancel"), 15)
        arcforge.press("Cancel")

    with step("Quit with nothing to ask"):
        arcforge.minimize_all()
        arcforge.menu("ArcForge", "Quit ArcForge")
        arcforge.ends()

    with step("Quit with unsaved changes"):
        arcforge.open(one)
        arcforge.menu("Archive", "New Folder")
        eventually("no folder was added", lambda: arcforge.shows("Untitled Folder") or arcforge.shows("untitled folder"), 10)
        arcforge.minimize(one.name)
        arcforge.menu("ArcForge", "Quit ArcForge")
        eventually("the question did not come", lambda: arcforge.shows("Do you want to save"), 15)
        if arcforge.window(one.name)[1]:
            raise Failed("the window that asks is in the Dock")
        arcforge.press("Cancel")
        time.sleep(1)
        if arcforge.pid not in arcforge.running():
            raise Failed("ArcForge quit after Cancel")

    with step("Quit again without saving"):
        arcforge.minimize(one.name)
        arcforge.menu("ArcForge", "Quit ArcForge")
        eventually("the question did not come again", lambda: arcforge.shows("Do you want to save"), 15)
        arcforge.press("Don’t Save" if arcforge.shows("Don’t Save") else "Don't Save")
        arcforge.ends()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--app", type=Path, required=True, help="an unpacked ArcForge.app")
    parser.add_argument("--directory", type=Path, required=True, help="a new directory for the evidence")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("this check needs macOS")
    directory = args.directory.resolve()
    directory.mkdir(parents=True)
    archives = [directory / "One.zip", directory / "Two.zip"]
    for archive in archives:
        with zipfile.ZipFile(archive, "w") as contents:
            contents.writestr(f"{archive.stem}.txt", "text")
    arcforge = ArcForge(args.app.resolve(), directory)
    steps = []

    class step:
        def __init__(self, name):
            self.name = name

        def __enter__(self):
            print(self.name, flush=True)

        def __exit__(self, kind, error, _):
            shot = directory / f"{len(steps) + 1:02}.png"
            subprocess.run(["screencapture", "-x", shot])
            windows = arcforge.windows() if arcforge.pid in arcforge.running() else []
            steps.append({"step": self.name, "error": str(error) if error else None, "windows": windows})

    try:
        check(arcforge, archives, step)
    except Failed as error:
        print(f"check_macos_minimized_windows: {error}", file=sys.stderr)
        return 1
    finally:
        for pid in arcforge.running():
            os.kill(pid, 15)
        (directory / "evidence.json").write_text(json.dumps(steps, ensure_ascii=False, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
