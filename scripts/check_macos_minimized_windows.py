#!/usr/bin/env python3
"""Use ArcForge's menu bar while its archive windows are in the Dock (#969).

eframe draws only windows that can be seen. The menu bar stays usable without
one, so ArcForge has to run its commands anyway:

- Settings opens, and changes made there take effect. The archive window stays
  in the Dock, also when it is the second one.
- New Window opens a window, and the others stay in the Dock.
- Open brings the window back, because its panel belongs there.
- The menu bar still works after the last window that was not in the Dock has
  closed, whichever window that was.
- Quit ends ArcForge without showing a window that has nothing to ask. A window
  with unsaved changes in Full comes back and asks (#968). Free omits
  New Folder and exits without modifying the ZIP.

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
TOGGLE, SETTING = "Show hidden items in Files", "show_hidden_files"
WINDOWS = """
tell application "System Events" to tell (first process whose unix id is %d)
    set found to {}
    repeat with one in windows
        set minimized to "unknown"
        try
            set minimized to value of attribute "AXMinimized" of one
        end try
        set end of found to (name of one) & tab & minimized & tab & (count of sheets of one)
    end repeat
    set AppleScript's text item delimiters to linefeed
    return found as text
end tell
"""
CLOSE = """
tell application "System Events" to tell (first process whose unix id is %d)
    set one to first window whose name contains "%s"
    perform action "AXPress" of (first button of one whose subrole is "AXCloseButton")
end tell
"""


class Failed(Exception):
    pass


class ArcForge:
    def __init__(self, app, directory):
        self.app, self.directory = app, directory
        self.home = directory / "home"
        self.home.mkdir()
        self.temporary = directory / "temporary"
        self.temporary.mkdir()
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
                "--env", f"ARCFORGE_PORTABLE_HOME={self.home}",
                "--env", f"TMPDIR={self.temporary}/", archive,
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
        return [(name, minimized == "true", int(sheets)) for name, minimized, sheets in rows
                if minimized in ("true", "false")]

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
        # System Events can return an incomplete list while Settings opens.
        # Retry a missing document only. A visible document fails on the
        # first observation, with that same snapshot in the report.
        for attempt in range(5):
            if attempt:
                time.sleep(0.25)
            windows = self.windows()
            matches = [minimized for title, minimized, _ in windows if name in title]
            if matches:
                if not all(matches):
                    raise Failed(f"{name} left the Dock: {windows}")
                return
        raise Failed(f"Could not observe {name} in the Dock: {windows}")

    def ends(self, unseen=False):
        """Wait for the end, which must not show a window when `unseen`."""
        def ended():
            if unseen and (seen := [name for name, minimized, _ in self.windows() if not minimized]):
                raise Failed(f"a window came back to close: {seen}")
            return self.pid not in self.running()

        eventually("ArcForge did not quit", ended, 15)

    def closes_beside_the_dock(self, name, other):
        """Close one window while the other is in the Dock, and use the menu bar."""
        subprocess.run(["osascript", "-e", CLOSE % (self.pid, name)], check=True, capture_output=True)
        eventually(f"{name} did not close", lambda: not self.window(name), 10)
        self.menu("ArcForge", "Settings…")
        eventually("Settings did not open", lambda: self.shows(TOGGLE))
        self.stays_in_the_dock(other)
        self.menu("File", "Close Archive")
        eventually("Settings did not close", lambda: not self.shows(TOGGLE))
        self.menu("ArcForge", "Quit ArcForge")
        self.ends(unseen=True)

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


def check(arcforge, archives, step, variant):
    one, two = archives

    with step("Settings of a window in the Dock"):
        arcforge.open(one)
        arcforge.minimize(one.name)
        arcforge.menu("ArcForge", "Settings…")
        eventually("Settings did not open", lambda: arcforge.shows(TOGGLE))
        arcforge.stays_in_the_dock(one.name)
        arcforge.menu("File", "Close Archive")
        eventually("Settings did not close", lambda: not arcforge.shows(TOGGLE))

    with step("New Window beside a window in the Dock"):
        before = len(arcforge.windows())
        arcforge.menu("File", "New Window")
        eventually("no window opened", lambda: len(arcforge.windows()) == before + 1)
        arcforge.stays_in_the_dock(one.name)

    with step("Settings of the second window"):
        arcforge.open(two)
        arcforge.minimize_all()
        arcforge.menu("ArcForge", "Settings…")
        eventually("Settings did not open", lambda: arcforge.shows(TOGGLE))
        arcforge.stays_in_the_dock(two.name)
        old = arcforge.settings().get(SETTING, False)
        arcforge.press(TOGGLE)
        eventually("the setting was not kept", lambda: arcforge.settings().get(SETTING, False) != old, 10)
        arcforge.stays_in_the_dock(two.name)
        arcforge.menu("File", "Close Archive")
        eventually("Settings did not close", lambda: not arcforge.shows(TOGGLE))

    with step("Open brings the window back"):
        arcforge.minimize_all()
        arcforge.menu("File", "Open…")
        eventually("the window stayed in the Dock", lambda: not all(m for _, m, _ in arcforge.windows()), 10)
        eventually("no panel opened", lambda: arcforge.shows("Cancel"), 15)
        arcforge.press("Cancel")

    with step("Quit with nothing to ask"):
        arcforge.minimize_all()
        arcforge.menu("ArcForge", "Quit ArcForge")
        arcforge.ends(unseen=True)

    with step("Close the first window beside one in the Dock"):
        arcforge.open(one)
        arcforge.menu("File", "New Window")
        eventually("no window opened", lambda: arcforge.window("Untitled"))
        arcforge.minimize("Untitled")
        arcforge.closes_beside_the_dock(one.name, "Untitled")

    with step("Close the second window beside the first in the Dock"):
        arcforge.open(one, two)
        arcforge.open(one)
        arcforge.minimize(one.name)
        arcforge.closes_beside_the_dock(two.name, one.name)

    check_quit(arcforge, one, step, variant)
    check_namesakes(arcforge, one, step)


def check_quit(arcforge, one, step, variant):
    if variant == "free":
        with step("Free omits New Folder and quits without editing the ZIP"):
            before = one.read_bytes()
            arcforge.open(one)
            eventually("Test Archive unavailable in Free",
                       lambda: arcforge.use("available", "Archive", "Test Archive").returncode == 0)
            result = arcforge.use("available", "Archive", "New Folder")
            if result.returncode != 1 or result.stderr.strip() != "No menu item New Folder":
                raise Failed("Free must omit New Folder from the Archive menu")
            arcforge.minimize(one.name)
            arcforge.menu("ArcForge", "Quit ArcForge")
            arcforge.ends(unseen=True)
            if one.read_bytes() != before:
                raise Failed("Quitting changed the ZIP")
        return

    def ask_to_quit(reply):
        arcforge.minimize(one.name)
        arcforge.menu("ArcForge", "Quit ArcForge")
        eventually("the question did not come", lambda: arcforge.shows("Do you want to save"), 15)
        # System Events can omit the document during restoration even
        # though the accessibility search already sees the save question.
        for attempt in range(5):
            if attempt:
                time.sleep(0.25)
            owner = arcforge.window(one.name)
            if owner is None:
                continue
            if owner[0] not in (one.name, f"{one.name} – Edited") or owner[1] is None:
                continue
            if owner[1] is True:
                raise Failed(f"{one.name} is asking to save from the Dock")
            if owner[1] is False and owner[2] == 1:
                # The tool must find the question and press the button on
                # that same sheet. Never retry a potentially delivered press.
                result = arcforge.use("save-sheet", owner[0], one.name, reply)
                if result.returncode:
                    raise Failed(f"Could not answer {one.name}: {result.stderr.strip()}")
                return
        raise Failed(f"Could not observe the save sheet on {one.name}: {owner}")

    before = one.read_bytes()
    with step("Quit with unsaved changes"):
        arcforge.open(one)
        arcforge.menu("Archive", "New Folder")
        eventually("no folder was added", lambda: arcforge.shows("untitled folder"), 10)
        ask_to_quit("Cancel")
        eventually("Cancel did not return to the edit", lambda: (
            (owner := arcforge.window(one.name)) and owner[1] is False and owner[2] == 0
            and arcforge.shows("untitled folder")
        ), 10)
        if arcforge.pid not in arcforge.running():
            raise Failed("ArcForge quit after Cancel")
        if one.read_bytes() != before:
            raise Failed("Cancel changed the ZIP")

    with step("Quit again without saving"):
        ask_to_quit("Don’t Save")
        arcforge.ends()
        if one.read_bytes() != before:
            raise Failed("Discarding the edit changed the ZIP")


def check_namesakes(arcforge, one, step):
    # #1203 A20 and N02. Both document windows have the same file name.
    # Use distinct records to verify which window the menu actually targets.
    name = "Field notes.zip"
    coast, lake = [arcforge.directory / place / name for place in ("Coast", "Lake")]
    for path in (coast, lake):
        path.parent.mkdir()
        with zipfile.ZipFile(path, "x") as archive:
            archive.writestr("Field notes.txt", "Text")
            archive.writestr(f"{path.parent.name}.txt", path.parent.name)
    with step("Two documents with the same name"):
        arcforge.open(coast)
        arcforge.minimize(name)
        arcforge.open(lake)
        for place in ("Coast", "Lake"):
            title = f"{name} — {place}"
            eventually(f"Missing document title for {place}", lambda: arcforge.window(title))
            eventually(f"Missing Window item for {place}",
                       lambda: arcforge.use("available", "Window", title).returncode == 0)
        arcforge.stays_in_the_dock(f"{name} — Coast")

    with step("Window menu brings back the matching parent"):
        for place in ("Coast", "Lake"):
            title = f"{name} — {place}"
            arcforge.menu("Window", title)
            eventually(f"Wrong active document for {place}",
                       lambda: arcforge.use("main-row", title, f"{place}.txt").returncode == 0)

    with step("Closing one document restores the short title"):
        arcforge.menu("File", "Close Archive")
        eventually("the remaining archive lost its title", lambda: any(
            title == name for title, _, _ in arcforge.windows()
        ))
        arcforge.menu("Window", name)
        eventually("Wrong surviving document", lambda: arcforge.use("main-row", name, "Coast.txt").returncode == 0)
    arcforge.menu("ArcForge", "Quit ArcForge")
    arcforge.ends()

    with step("Open the matching file from Recents after relaunch"):
        arcforge.open(one)
        recent = ("File", "Open Recent")
        for path in (coast, lake):
            eventually(f"Missing recent document in {path.parent.name}",
                       lambda: arcforge.use("available", *recent, str(path)).returncode == 0)
        arcforge.menu(*recent, str(lake))
        eventually("Open Recent chose the wrong file",
                   lambda: arcforge.use("main-row", name, "Lake.txt").returncode == 0)
        arcforge.menu(*recent, "Remove from Recents", str(lake))
        arcforge.menu(*recent, name)
        eventually("Remove from Recents forgot the other file",
                   lambda: arcforge.use("main-row", name, "Coast.txt").returncode == 0)
        for path in (coast, lake):
            with zipfile.ZipFile(path) as archive:
                if archive.read(f"{path.parent.name}.txt") != path.parent.name.encode():
                    raise Failed("Opening or forgetting a recent document changed the archive")
    arcforge.menu("ArcForge", "Quit ArcForge")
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
    info = json.loads((args.app / "Contents/Resources/BUILD-INFO.json").read_text())
    variant = info.get("variant")
    revision = info.get("source_commit")
    if variant not in ("free", "full") or not revision or revision != os.environ.get("GITHUB_SHA", revision):
        parser.error("expected a direct package from the checked revision")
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
            steps.append({"step": self.name, "error": str(error) if error else None, "windows": windows,
                          "variant": variant, "source_commit": revision})

    try:
        check(arcforge, archives, step, variant)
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
