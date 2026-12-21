"""Capture Settings, Activity, Find a Command and the menus on Linux.

Set ARCFORGE_CAPTURE_CONCURRENCY=1 to choose one worker, restart and choose three.
Set ARCFORGE_CAPTURE_WRITER to the path of tests/fixtures/7z-writer-settings.json
to edit a saved 7z preset and verify the saved thread count.

Run it through run_linux_desktop_replay.sh, which starts an Openbox X11,
GNOME Shell Wayland or Plasma Wayland session:

    ARCFORGE_CAPTURE_APPEARANCE=dark scripts/run_linux_desktop_replay.sh \
        plasma target/debug/arcforge OUTPUT COMMIT capture_linux_settings_activity.py

The replay uses keys only. Every entry of the activity log comes from a real
operation in this session: a test and, after a restart, one that fails. The
last step of the first start moves the archive with File > Move Archive To.
Beside each frame, replay.json has what AT-SPI says about the window: its
controls with their roles, names and descriptions, and the focused element.
Set ARCFORGE_CAPTURE_FUTURE_SETTINGS=1 to capture only the newer-schema notice.
Set ARCFORGE_CAPTURE_RUNNING_ACTIVITY to the ZIP made by check_running_activity.py
for a separate run which uses Stop on the selected test.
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
from linux_menu_bar import menu_bar

ARCHIVE = "Field notes.zip"
DAMAGED = "Damaged notes.zip"
SHELF = "Trip archives"
SETTINGS, ACTIVITY, COMMANDS = "ArcForge Settings", "Activity", "Find a Command"
PAGES = ["General", "Toolbar", "Columns", "Extracting", "Creating and Saving", "Opening Files", "Formats",
         "Places", "Filters", "Presets", "Passwords", "Advanced"]
MENUS = menu_bar(os.environ.get("XDG_CURRENT_DESKTOP", ""))


def make_archive(path, damaged=False):
    with zipfile.ZipFile(path, "x") as archive:
        for number in range(1, 4):
            entry = zipfile.ZipInfo(f"Notes/Day {number}.txt", (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, f"Field notes, day {number}.\n" * 40)
    if damaged:
        data = bytearray(path.read_bytes())
        at = data.index(b"Field notes, day 2.")
        data[at] ^= 0xFF
        path.write_bytes(data)


def run(application, output, source):
    session = os.environ["ARCFORGE_REPLAY_SESSION"]
    appearance = os.environ.get("ARCFORGE_CAPTURE_APPEARANCE", "light")
    future_settings = os.environ.get("ARCFORGE_CAPTURE_FUTURE_SETTINGS") == "1"
    wayland = session != "x11"
    output.mkdir()
    portable, home = output / "settings", output / "home"
    portable.mkdir()
    (home / SHELF).mkdir(parents=True)
    settings_file = portable / "settings.json"
    preferences = {"appearance": appearance, "window": {"width": 1180, "height": 740},
         # The second folder is not there, as on a drive that is not connected.
         "favorite_places": [{"label": place.name, "path": {"encoding": "unix-bytes-hex", "value": os.fsencode(place).hex()}}
                             for place in (home / SHELF, home / "Backup drive")]}
    if future_settings:
        preferences["schema_version"] = 99
    original_settings = (json.dumps(preferences) + "\n").encode()
    settings_file.write_bytes(original_settings)
    make_archive(output / ARCHIVE)
    make_archive(output / DAMAGED, damaged=True)
    digests = {name: hashlib.sha256((output / name).read_bytes()).hexdigest() for name in (ARCHIVE, DAMAGED)}
    trace = output / "client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "HOME": str(home)}
    if wayland:
        env["WAYLAND_DEBUG"] = "client"
        env.pop("DISPLAY", None)
    report = {
        "source": source, "session": session, "appearance": appearance, "architecture": platform.machine(),
        "application_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
        "frames": {}, "findings": [], "status": "failed",
    }
    findings = report["findings"]
    desktop = pyatspi.Registry.getDesktop(0)
    process = None

    def workspace():
        return next((app for app in desktop if app and app.name == "arcforge"), None)

    def titles():
        if wayland:
            return {title: state["keyboard_focus"] for title, state in window_state(trace).items()}
        try:
            active = xdotool("getactivewindow")
            return {xdotool("getwindowname", active): xdotool("getwindowpid", active) == str(process.pid)}
        except subprocess.CalledProcessError:
            return {}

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

    def focused(title):
        return expect(f"{title} has the keyboard", lambda: titles().get(title))

    def window(title):
        app = workspace()
        if app is None:
            return None
        return next((child for child in app if child and child.name == title), None)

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
        root = window(title)
        if root is None:
            return []
        plain = ("panel", "filler", "unknown", "label", "static", "scroll pane", "section")
        found = []
        for node in walk(root):
            try:
                if node.getRoleName() not in plain or node.getState().contains(pyatspi.STATE_FOCUSED):
                    found.append(describe(node))
            except (LookupError, RuntimeError):
                continue
        return found

    def frame(name, title=None):
        time.sleep(0.8)
        try:
            capture(output, name)
        except AssertionError:
            # The caret of a search field blinks, so two frames can differ.
            # The last one is kept.
            report.setdefault("unsettled_frames", []).append(name)
        report["frames"][name] = {"window": title, "windows": titles()}
        if title:
            seen = report["frames"][name]["controls"] = controls(title)
            unnamed = [node for node in seen if not node["name"]
                       and node["role"] in ("push button", "button", "check box", "toggle button", "entry",
                                            "text", "combo box", "table", "list box", "tree table")]
            if unnamed:
                findings.append(f"{name}: controls without a name: {unnamed}")

    def menu_item(name):
        """Press Down in an open menu until the item has the keyboard."""
        for _ in range(40):
            app = workspace()
            for node in walk(app) if app else ():
                try:
                    if node.name.startswith(name) and node.getState().contains(pyatspi.STATE_FOCUSED):
                        return True
                except (LookupError, RuntimeError):
                    continue
            keys("Down")
            time.sleep(0.2)
        findings.append(f"the menu item {name} is not reached")
        return False

    def start(archive, log):
        nonlocal process
        process = subprocess.Popen([str(application), str(output / archive)], env=env, stdout=log, stderr=log)
        focused(f"{Path(archive).name} — ArcForge")
        time.sleep(1.5)

    def stop():
        keys("ctrl+q")
        try:
            report.setdefault("exits", []).append(process.wait(timeout=15))
        except subprocess.TimeoutExpired:
            findings.append("Ctrl+Q did not quit ArcForge")
            process.terminate()
            process.wait(timeout=10)

    def log_length():
        log = portable / "activity.jsonl"
        return len(log.read_text().splitlines()) if log.exists() else 0

    def test_archive(entries):
        keys("ctrl+t")
        expect(f"{entries} operations in the log", lambda: log_length() >= entries)
        time.sleep(1.0)

    def running_activity(archive, log):
        from check_running_activity import verify
        from check_wayland_archive_go import snapshot

        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        report["fixture_sha256"] = digest
        start(archive, log)
        keys("ctrl+t")
        time.sleep(0.35)
        keys("ctrl+j")
        focused(ACTIVITY)
        expect("Activity list", lambda: controls(ACTIVITY))

        def focus(name):
            for _ in range(16):
                seen = controls(ACTIVITY)
                if any(c.get("focused") and c["role"] != "frame" and c["name"] == name for c in seen):
                    return
                keys("Tab")
                time.sleep(0.12)
            raise AssertionError(f"Tab did not reach {name} in Activity")

        def selected(canceled):
            seen = controls(ACTIVITY)
            row = next((c for c in seen if c.get("selected") and archive.name in c["name"]), None)
            button = next((c for c in seen if c["name"] == "Stop"), None)
            if (row and button and button.get("disabled", False) == canceled
                    and ("was canceled." in row["name"]) == canceled):
                return seen
            return None

        def observe(name, canceled):
            focus("Activity")
            keys("Home")
            report["frames"][name] = {"window": ACTIVITY}
            seen = expect(name, lambda: selected(canceled), timeout=3)
            report["frames"][name]["controls"] = seen or controls(ACTIVITY)
            if not seen:
                raise AssertionError(f"Wrong selection or Stop state in {name}")
            # Progress changes from frame to frame. Bracket one snapshot
            # with two observations of the selected job and the button.
            time.sleep(0.25)
            snapshot(output / f"{name}.png")
            if not selected(canceled) or log_length() != int(canceled):
                raise AssertionError(f"Activity changed during {name}")

        observe("01-activity-running", False)
        focus("Stop")
        keys("space")
        if not expect("canceled test in the log", lambda: log_length() == 1):
            raise AssertionError("Stop did not end the test")
        observe("02-activity-canceled", True)
        keys("Escape")
        focused(f"{archive.name} — ArcForge")
        stop()
        verify(archive, portable / "activity.jsonl")
        if hashlib.sha256(archive.read_bytes()).hexdigest() != digest or report["exits"] != [0]:
            raise AssertionError("The test changed the archive or ArcForge did not exit cleanly")
        report["checked_canceled_test"] = True
        report["status"] = "failed" if findings else "passed"
        return 1 if findings else 0

    try:
        with trace.open("xb") as log:
            if running := os.environ.get("ARCFORGE_CAPTURE_RUNNING_ACTIVITY"):
                return running_activity(Path(running).resolve(), log)
            if fixture := os.environ.get("ARCFORGE_CAPTURE_WRITER"):
                settings_file.write_bytes(Path(fixture).read_bytes())
                start(ARCHIVE, log)
                title = "Preset “Weekly”"

                def reach(name, window_title, key="Tab", role=None):
                    for _ in range(24):
                        seen = controls(window_title)
                        if any((node.get("focused") or key == "Down" and node.get("selected"))
                               and (role is None or node["role"] == role)
                               and node["name"].startswith(name) for node in seen):
                            return
                        keys(key)
                        time.sleep(0.2)
                    raise AssertionError(f"Could not reach {name} via {key} in {seen}")

                keys("ctrl+comma")
                focused(SETTINGS)
                time.sleep(0.6)
                reach("Presets", SETTINGS, "Down")
                frame("01-presets", SETTINGS)
                reach("Presets", SETTINGS, role="list box")
                keys("Down")
                time.sleep(0.4)
                if not any(node.get("selected") and node["name"].startswith("Weekly")
                           for node in controls(SETTINGS)):
                    keys("space")
                    time.sleep(0.5)
                frame("01-selected", SETTINGS)
                reach("Edit", SETTINGS)
                keys("space")
                focused(title)
                time.sleep(0.6)
                if os.environ.get("ARCFORGE_CAPTURE_NAMING") == "1":
                    reach("Name pattern", title)
                    frame("01-pattern-before", title)
                    keys("ctrl+a")
                    xdotool("type", "--delay", "60", "Weekly-{name}-final")
                    keys("Tab")
                    expect("the saved name pattern",
                           lambda: json.loads(settings_file.read_text())["presets"][0]["value"].get("name_pattern")
                           == "Weekly-{name}-final")
                    frame("01-pattern-after", title)
                    reach("General", title)
                reach("Format", title, "Down")
                frame("02-writer", title)
                reach("Compression threads", title)
                keys("Return")
                time.sleep(0.4)
                frame("03-thread-menu")
                if not menu_item("3"):
                    raise AssertionError("The menu did not offer three compression threads")
                keys("Return")
                expect("the saved thread count",
                       lambda: json.loads(settings_file.read_text())["presets"][0]["value"]["threads"] == 3)
                frame("04-chosen", title)
                report["writer"] = json.loads(settings_file.read_text())["presets"][0]["value"]
                keys("Escape")
                if expect("return from the preset", lambda: titles().get(SETTINGS) or
                          titles().get(f"{ARCHIVE} — ArcForge")) and titles().get(SETTINGS):
                    keys("Escape")
                focused(f"{ARCHIVE} — ArcForge")
                stop()
                report["status"] = "failed" if findings else "passed"
                return 1 if findings else 0
            start(ARCHIVE, log)
            if os.environ.get("ARCFORGE_CAPTURE_CONCURRENCY") == "1":
                values = []
                for number, wanted in enumerate((1, 3), 1):
                    if number == 2:
                        start(ARCHIVE, log)
                    keys("ctrl+comma")
                    focused(SETTINGS)
                    time.sleep(0.7)
                    keys("Down")
                    for _ in range(len(PAGES)):
                        time.sleep(0.18)
                        if any(node.get("selected") and node["name"] == "Advanced"
                               for node in controls(SETTINGS)):
                            break
                        keys("Down")
                    frame(f"0{number}-advanced", SETTINGS)
                    label = "Concurrent operations"
                    for _ in range(12):
                        keys("Tab")
                        time.sleep(0.25)
                        current = [node for node in controls(SETTINGS) if node.get("focused")]
                        if any(label in node["name"] for node in current):
                            break
                    else:
                        raise AssertionError(f"Tab missed {label}, focused {current}")
                    report.setdefault("limits", []).append(current)
                    frame(f"0{number}-focused", SETTINGS)
                    keys("Return")
                    time.sleep(0.4)
                    frame(f"0{number}-menu")
                    if not menu_item(str(wanted)):
                        raise AssertionError(f"Missing operation count {wanted}")
                    keys("Return")
                    expect("the saved operation count",
                           lambda: json.loads(settings_file.read_text()).get("job_concurrency") == wanted)
                    values.append(wanted)
                    frame(f"0{number}-chosen", SETTINGS)
                    keys("Escape")
                    focused(f"{ARCHIVE} — ArcForge")
                    stop()
                report["concurrency"] = values
                report["status"] = "failed" if findings else "passed"
                return 1 if findings else 0
            if future_settings:
                notice = "A newer ArcForge wrote these settings. Changes last until you quit."

                def has_notice(title):
                    root = window(title)
                    return root and any(node.name == notice for node in walk(root))

                archive = f"{ARCHIVE} — ArcForge"
                expect("the startup notice", lambda: has_notice(archive), timeout=5)
                frame("01-status-notice", archive)
                keys("ctrl+comma")
                focused(SETTINGS)
                expect("the Settings notice", lambda: has_notice(SETTINGS))
                frame("02-settings-notice", SETTINGS)
                keys("Escape")
                focused(archive)
                stop()
                report["settings_unchanged"] = settings_file.read_bytes() == original_settings
                if not report["settings_unchanged"]:
                    findings.append("the newer settings file was changed")
                report["status"] = "failed" if findings else "passed"
                return 1 if findings else 0
            test_archive(1)
            frame("01-archive-tested")
            for access_key, name in MENUS:
                keys(f"alt+{access_key}")
                frame(f"02-menu-{name.lower()}")
                keys("Escape")
                time.sleep(0.3)

            keys("ctrl+comma")
            focused(SETTINGS)
            # The search field has the keyboard, and Down goes to the pages.
            frame("03-settings-0-opened", SETTINGS)
            keys("Down")
            for number, page in enumerate(PAGES):
                if number:
                    keys("Down")
                frame(f"03-settings-{number + 1}-{page.lower().replace(' ', '-')}", SETTINGS)
                seen = report["frames"][f"03-settings-{number + 1}-{page.lower().replace(' ', '-')}"]["controls"]
                if not any(node["name"] == page and node.get("selected") for node in seen):
                    findings.append(f"the page {page} is not the selected one")
            keys("ctrl+f")
            xdotool("type", "--delay", "40", "quarantine")
            frame("04-settings-search", SETTINGS)
            keys("Escape")
            time.sleep(0.4)
            if SETTINGS in titles():
                keys("Escape")
            expect("Settings closed", lambda: SETTINGS not in titles())

            keys("ctrl+shift+p")
            focused(COMMANDS)
            xdotool("type", "--delay", "40", "unzip")
            frame("05-find-a-command", COMMANDS)
            keys("Escape")
            time.sleep(0.4)
            if COMMANDS in titles():
                keys("Escape")
            expect("Find a Command closed", lambda: COMMANDS not in titles())

            keys("alt+f")
            time.sleep(0.5)
            if menu_item("Move Archive To"):
                keys("Right")
                time.sleep(0.5)
                if menu_item(SHELF):
                    frame("09-move-archive-to")
                    keys("Return")
                    expect("the archive moved", (home / SHELF / ARCHIVE).is_file)
                    time.sleep(1.0)
                    frame("10-archive-moved")
            stop()

            start(DAMAGED, log)
            test_archive(2)
            frame("06-test-failed")
            keys("Escape")
            focused(f"{DAMAGED} — ArcForge")
            # The compositor gives the keyboard back before the alert's
            # process has ended and its answer arrives.
            time.sleep(1.0)
            keys("ctrl+j")
            focused(ACTIVITY)
            frame("07-activity", ACTIVITY)
            keys("Down")
            keys("Home")
            frame("08-activity-report", ACTIVITY)
            keys("Escape")
            time.sleep(0.4)
            if ACTIVITY in titles():
                keys("Escape")
            expect("Activity closed", lambda: ACTIVITY not in titles())
            stop()
        places = {ARCHIVE: home / SHELF / ARCHIVE, DAMAGED: output / DAMAGED}
        for name, digest in digests.items():
            assert hashlib.sha256(places[name].read_bytes()).hexdigest() == digest, f"{name} changed"
        assert not (output / ARCHIVE).exists(), "the moved archive is still in its old folder"
        entries = [json.loads(line) for line in (portable / "activity.jsonl").read_text().splitlines()]
        report["activity"] = [{key: entry.get(key) for key in ("kind", "outcome", "summary")} for entry in entries]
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
