"""Capture Select by Filter, presets and the actions afterward on Linux.

Run it through run_linux_desktop_replay.sh:

    ARCFORGE_CAPTURE_APPEARANCE=dark ARCFORGE_REPLAY_SCREEN=1440x900 \
        scripts/run_linux_desktop_replay.sh \
        plasma target/debug/arcforge OUTPUT COMMIT capture_linux_filters_presets.py

The replay uses keys only. It filters an archive of notes and photos, makes an
archive with a preset, extracts one with a preset whose last step cannot
finish, and opens the pages of Settings that keep filters and presets. Beside
the frames, replay.json has what AT-SPI says about each window.
"""

import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import zipfile

import pyatspi

from check_wayland_archive_go import keys, walk
from check_wayland_window_captions import capture, window_state
from check_x11_archive_open_scroll import xdotool

ARCHIVE = "Field notes.zip"
WORKSPACE = f"{ARCHIVE} — ArcForge"
SETTINGS, FILTER = "ArcForge Settings", "Select by Filter"
KEPT = "Plan.txt"
CONTROLS = ("push button", "button", "check box", "toggle button", "entry", "text", "combo box", "table",
            "list box", "tree table", "spin button")
PLAIN = ("panel", "filler", "unknown", "label", "static", "scroll pane", "section")


def make_archive(path):
    with zipfile.ZipFile(path, "x") as archive:
        def add(name, data, month):
            entry = zipfile.ZipInfo(name, (2026, month, 15, 10, 30, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(entry, data)
        add(KEPT, "Harbor, old town, forest.\n", 1)
        for day in range(1, 5):
            add(f"Notes/Day {day}.txt", f"Field notes, day {day}.\n" * 40 * day, 2)
            add(f"Photos/Day {day}/Harbor {day}.jpg", os.urandom(9000 * day), 3)
            add(f"Photos/Day {day}/Harbor {day}.raw", os.urandom(40000 * day), 3)
        add("Photos/.DS_Store", b"\0" * 6148, 3)
        add("Drafts/", b"", 4)


def saved(name, value):
    return {"id": hashlib.sha256(name.encode()).hexdigest()[:32], "name": name, "value": value}


def settings(appearance, home):
    folder = lambda name: str(home / name)
    return {
        "appearance": appearance, "window": {"width": 1180, "height": 740},
        "filters": [
            saved("Photos without previews", {
                "version": 1,
                "include": {"path": {"test": "glob", "value": "Photos/**"}},
                "exclude": {"any": [{"name": {"test": "glob", "value": "*.jpg"}},
                                    {"name": {"test": "is", "value": ".DS_Store"}}]}}),
            saved("Large files of this year", {
                "version": 1,
                "include": {"all": [{"size": {"test": "larger_than", "value": 50000}},
                                    {"modified": {"test": "since", "value": "2026-01-01"}}]}}),
        ],
        "presets": [
            saved("Notes for the shelf", {
                "version": 1, "kind": "create", "format": "7z",
                "destination": {"place": "folder", "folder": folder("Shelf")},
                "filter": {"version": 1, "include": "everything",
                           "exclude": {"name": {"test": "glob", "value": "*.log"}}},
                "after": {"version": 1, "notify": True}}),
            saved("Small parts", {
                "version": 1, "kind": "create", "format": "rar", "level": 5,
                "volume_size": 100000000, "recovery_record": 3}),
            saved("Unpack and file away", {
                "version": 1, "kind": "extract",
                "destination": {"place": "folder", "folder": folder("Inbox")},
                "placement": "existing_folder", "existing_files": "skip", "preserve_metadata": True,
                "after": {"version": 1, "sources": {"action": "move", "folder": folder("Done")}}}),
        ],
    }


def run(application, output, source):
    session = os.environ["ARCFORGE_REPLAY_SESSION"]
    appearance = os.environ.get("ARCFORGE_CAPTURE_APPEARANCE", "light")
    assert session != "x11", "the window titles come from the Wayland protocol"
    output.mkdir()
    portable, home = output / "settings", output / "home"
    portable.mkdir()
    for name in ("Shelf", "Inbox", "Done", "Reports"):
        (home / name).mkdir(parents=True)
    (home / "Reports" / "Summary.txt").write_text("All notes are in.\n" * 30)
    (home / "Reports" / "build.log").write_text("noise\n" * 30)
    # The extraction skips this file, so the archive has to stay.
    (home / "Inbox" / KEPT).write_text("An older plan.\n")
    (portable / "settings.json").write_text(json.dumps(settings(appearance, home)) + "\n")
    make_archive(output / ARCHIVE)
    digest = hashlib.sha256((output / ARCHIVE).read_bytes()).hexdigest()
    trace = output / "client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "HOME": str(home), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    report = {
        "source": source, "session": session, "appearance": appearance, "architecture": platform.machine(),
        "application_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
        "frames": {}, "findings": [], "status": "failed",
    }
    findings = report["findings"]
    desktop = pyatspi.Registry.getDesktop(0)

    def workspace():
        return next((app for app in desktop if app and app.name == "arcforge"), None)

    def titles():
        return {title: state["keyboard_focus"] for title, state in window_state(trace).items()}

    def expect(step, predicate, timeout=12):
        until = time.monotonic() + timeout
        while time.monotonic() < until:
            try:
                if result := predicate():
                    return result
            except (LookupError, RuntimeError):
                pass
            time.sleep(0.1)
        findings.append(f"{step}: not reached; windows: {titles()}")
        return None

    def window(title):
        app = workspace()
        return next((child for child in app if child and child.name == title), None) if app else None

    def describe(node):
        state = node.getState()
        seen = {"role": node.getRoleName(), "name": node.name}
        if node.description:
            seen["description"] = node.description
        for name in ("CHECKED", "SELECTED", "FOCUSED", "EXPANDED"):
            if state.contains(getattr(pyatspi, f"STATE_{name}")):
                seen[name.lower()] = True
        if not state.contains(pyatspi.STATE_SENSITIVE):
            seen["disabled"] = True
        return seen

    def controls(title):
        found = []
        root = window(title)
        for node in walk(root) if root else ():
            try:
                if node.getRoleName() not in PLAIN or node.getState().contains(pyatspi.STATE_FOCUSED):
                    found.append(describe(node))
            except (LookupError, RuntimeError):
                continue
        return found

    def frame(name, title=None):
        time.sleep(0.8)
        try:
            capture(output, name)
        except AssertionError:
            # The caret of a text field blinks, so two frames can differ.
            report.setdefault("unsettled_frames", []).append(name)
        report["frames"][name] = {"window": title, "windows": titles()}
        if title:
            seen = report["frames"][name]["controls"] = controls(title)
            if unnamed := [node for node in seen if not node["name"] and node["role"] in CONTROLS]:
                findings.append(f"{name}: controls without a name: {unnamed}")

    def reach(key, name, title=None, role=None):
        """Press `key` until the control with this name has the keyboard."""
        seen = []
        for _ in range(60):
            root = window(title) if title else workspace()
            for node in walk(root) if root else ():
                try:
                    if not node.getState().contains(pyatspi.STATE_FOCUSED):
                        continue
                    seen.append(f"{node.getRoleName()} {node.name}")
                    if node.name.startswith(name) and role in (None, node.getRoleName()):
                        return True
                except (LookupError, RuntimeError):
                    continue
            keys(key)
            time.sleep(0.2)
        findings.append(f"{name} is not reached; the keyboard was in {list(dict.fromkeys(seen))}")
        return False

    def submenu(menu, item, choice=None):
        keys(f"alt+{menu}")
        time.sleep(0.5)
        if reach("Down", item) and choice:
            keys("Right")
            time.sleep(0.5)
            reach("Down", choice)

    def choose(label, option, title):
        """Pick an option of a pop-up button."""
        if reach("Tab", label, title):
            keys("space")
            time.sleep(0.5)
            if reach("Down", option):
                keys("Return")
                time.sleep(1.0)

    def type_into(label, text, title):
        if reach("Tab", label, title):
            keys("ctrl+a")
            xdotool("type", "--delay", "40", text)
            time.sleep(1.0)

    def close(title):
        for _ in range(3):
            if title not in titles():
                return
            keys("Escape")
            time.sleep(0.5)
        expect(f"{title} closed", lambda: title not in titles())

    process = None
    try:
        with trace.open("xb") as log:
            process = subprocess.Popen([str(application), str(output / ARCHIVE)], env=env, stdout=log, stderr=log)
            expect("the archive has the keyboard", lambda: titles().get(WORKSPACE))
            time.sleep(1.5)

            submenu("e", "Select by Filter")
            frame("01-edit-menu")
            keys("Return")
            expect("the filter window has the keyboard", lambda: titles().get(FILTER))
            frame("02-filter-new", FILTER)
            type_into("Value", "harbor", FILTER)
            frame("03-filter-rule", FILTER)
            choose("Filter", "Photos without previews", FILTER)
            frame("04-filter-saved", FILTER)
            choose("Filter", "New Filter", FILTER)
            type_into("Value", "nothing like it", FILTER)
            frame("05-filter-takes-nothing", FILTER)
            choose("Filter", "Photos without previews", FILTER)
            if reach("Tab", "Select", FILTER, "button"):
                keys("space")
                expect("the filter window closed", lambda: FILTER not in titles())
                time.sleep(1.0)
                frame("06-filter-selected", WORKSPACE)

            submenu("a", "Extract with Preset", "Unpack and file away")
            frame("07-extract-with-preset")
            keys("Return")
            time.sleep(1.5)
            frame("08-extraction", WORKSPACE)
            reach("Tab", "More Options", WORKSPACE, "button")
            keys("space")
            time.sleep(0.5)
            frame("08b-extraction-options", WORKSPACE)
            if reach("Tab", "Continue…", WORKSPACE, "button"):
                # The system's dialog asks for the metadata; Extract is its default.
                keys("Return")
                time.sleep(2.0)
                frame("09-extraction-metadata")
                keys("Return")
                expect("the files are extracted", (home / "Inbox" / "Notes" / "Day 4.txt").is_file)
                time.sleep(2.0)
                frame("10-extraction-complete")
                keys("Return")
                time.sleep(1.5)
                frame("11-archive-stays")
                keys("Return")
                time.sleep(1.0)
                frame("12-after-the-alerts", WORKSPACE)

            submenu("f", "New Archive with Preset", "Notes for the shelf")
            frame("13-new-archive-with-preset")
            keys("Return")
            time.sleep(2.5)
            frame("14-choose-items")
            # Add Files… opens the desktop's panel.
            reach("Tab", "Add Files…", "New Archive")
            keys("Return")
            time.sleep(3.0)
            xdotool("type", "--delay", "20", str(home / "Reports" / "Summary.txt"))
            keys("Return")
            time.sleep(2.0)
            frame("15-items-chosen", "New Archive")
            reach("Tab", "More Options", "New Archive")
            keys("space")
            time.sleep(0.5)
            for _ in range(5):
                reach("Tab", "Next", "New Archive")
                keys("Return")
                time.sleep(0.5)
            frame("16-new-archive-save", "New Archive")
            keys("ctrl+Return")
            expect("the archive is made", lambda: list((home / "Shelf").glob("*.7z")))
            time.sleep(1.5)
            frame("17-archive-made")

            keys("ctrl+comma")
            expect("Settings has the keyboard", lambda: titles().get(SETTINGS))
            for page in ("Filters", "Presets"):
                reach("Down", page, SETTINGS)
                frame(f"18-settings-{page.lower()}", SETTINGS)
            close(SETTINGS)
            keys("ctrl+j")
            expect("Activity has the keyboard", lambda: titles().get("Activity"))
            frame("19-activity", "Activity")
            close("Activity")
            keys("ctrl+q")
            report["exit"] = process.wait(timeout=15)
        assert hashlib.sha256((output / ARCHIVE).read_bytes()).hexdigest() == digest, "the archive changed"
        assert (home / "Inbox" / KEPT).read_text() == "An older plan.\n", "a file that exists was replaced"
        report["shelf"] = sorted(path.name for path in (home / "Shelf").iterdir())
        report["status"] = "failed" if findings else "passed"
    finally:
        if process and process.poll() is None:
            process.kill()
            process.wait(timeout=10)
        (output / "replay.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps({"status": report["status"], "findings": findings}, indent=2, ensure_ascii=False))
    return 0 if not findings else 1


if __name__ == "__main__":
    sys.exit(run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3]))
