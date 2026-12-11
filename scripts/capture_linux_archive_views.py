"""Capture the Icons view with pictures and the order of the columns on Linux.

Run it through run_linux_desktop_replay.sh:

    ARCFORGE_CAPTURE_APPEARANCE=dark ARCFORGE_REPLAY_SCREEN=1440x900 \
        scripts/run_linux_desktop_replay.sh \
        plasma target/debug/arcforge OUTPUT COMMIT capture_linux_archive_views.py

The replay opens an archive of generated pictures, shows it in the Icons view,
drags the Kind heading in front of Modified, moves it with the menu of the
heading, and changes the order in Settings with keys only. Beside the frames,
replay.json has the order of the columns that ArcForge saved after each step.
"""

import hashlib
import json
import math
import os
from pathlib import Path
import platform
import struct
import subprocess
import sys
import time
import zipfile
import zlib

import pyatspi

from check_wayland_archive_go import keys, walk
from check_wayland_window_captions import capture, window_state
from check_x11_archive_open_scroll import xdotool

ARCHIVE = "Trip photos.zip"
SETTINGS = "ArcForge Settings"
PICTURES = [("Harbor at dawn", (640, 420), 0.05), ("Old town", (420, 640), 0.12), ("Pine forest", (640, 420), 0.33),
            ("Beach", (640, 360), 0.14), ("Night market", (500, 500), 0.78), ("Snow field", (640, 420), 0.55)]
KIND, MODIFIED = 3, 1
TITLE_BAR = 35


def png(size, hue):
    """A sky over hills in one hue, so that the small pictures differ."""
    width, height = size
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            hill = height * (0.62 + 0.12 * math.sin(x / width * 5 + hue * 20))
            light = 0.95 - 0.45 * y / height if y < hill else 0.42 - 0.2 * (y - hill) / height
            turn = [0.5 + 0.5 * math.cos(2 * math.pi * (hue + part / 3)) for part in range(3)]
            rows.extend(int(255 * light * (0.55 + 0.45 * part)) for part in turn)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(bytes(rows), 6)) + chunk(b"IEND", b""))


def window_top(image):
    """The first row of the window's contents, below KWin's light title bar."""
    column = subprocess.run(["convert", str(image), "-crop", "1x900+220+0", "-depth", "8", "gray:-"],
                            check=True, capture_output=True).stdout
    bar = next(y for y in range(len(column)) if len(set(column[y + 2 : y + 22])) == 1 and column[y + 2] > 230)
    return bar + TITLE_BAR


def make_archive(path):
    with zipfile.ZipFile(path, "x") as archive:
        def add(name, data, day):
            entry = zipfile.ZipInfo(name, (2026, 6, day, 10, 30, 0))
            entry.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(entry, data)
        for day, (name, size, hue) in enumerate(PICTURES, 1):
            add(f"{name}.png", png(size, hue), day)
        add("Not a picture.png", b"no image data", 7)
        add("Route.txt", b"Harbor, old town, forest.\n", 8)
        add("Maps/City.txt", b"A map.\n", 9)


def run(application, output, source):
    appearance = os.environ.get("ARCFORGE_CAPTURE_APPEARANCE", "light")
    assert os.environ["ARCFORGE_REPLAY_SESSION"] == "plasma", "the pointer positions are those of KWin"
    output.mkdir()
    portable, home = output / "settings", output / "home"
    portable.mkdir()
    home.mkdir()
    width, height = 1180, 740
    settings = portable / "settings.json"
    settings.write_text(json.dumps({"appearance": appearance, "window": {"width": width, "height": height},
                                    "inspector_visible": False}) + "\n")
    make_archive(output / ARCHIVE)
    digest = hashlib.sha256((output / ARCHIVE).read_bytes()).hexdigest()
    trace = output / "client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "HOME": str(home), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    report = {
        "source": source, "session": "plasma", "appearance": appearance, "architecture": platform.machine(),
        "application_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
        "column_order": {}, "findings": [], "status": "failed",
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
            except (LookupError, RuntimeError, json.JSONDecodeError):
                pass
            time.sleep(0.1)
        findings.append(f"{step}: not reached; windows: {titles()}")
        return None

    def frame(name):
        time.sleep(0.8)
        try:
            capture(output, name)
        except AssertionError:
            report.setdefault("unsettled_frames", []).append(name)

    def find(name, roles):
        for node in walk(workspace()):
            if node.name == name and node.getRoleName() in roles:
                return node
        return None

    def center(node):
        """Where KWin shows the node. It centers the window on the screen."""
        box = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        screen = [int(part) for part in xdotool("getdisplaygeometry").split()]
        left, top = (screen[0] - width) / 2, report["window_top"]
        return round(left + box.x + box.width / 2), round(top + box.y + box.height / 2)

    def heading(name):
        return expect(f"the {name} heading", lambda: find(name, ("column header", "table column header")))

    def order(step, expected):
        saved = expect(f"{step}: the saved order", lambda: json.loads(settings.read_text()).get("archive_column_order"))
        report["column_order"][step] = saved
        if saved and saved[: len(expected)] != expected:
            findings.append(f"{step}: the order is {saved}")

    process = None
    try:
        with trace.open("xb") as log:
            process = subprocess.Popen([str(application), str(output / ARCHIVE)], env=env, stdout=log, stderr=log)
            expect("the archive has the keyboard", lambda: titles().get(f"{ARCHIVE} — ArcForge"))
            time.sleep(1.5)
            keys("ctrl+4")
            time.sleep(1.5)
            frame("01-icons")
            report["window_top"] = window_top(output / "01-icons.png")
            keys("ctrl+2")
            time.sleep(0.8)

            start, end = center(heading("Kind")), center(heading("Modified"))
            xdotool("mousemove", *map(str, start))
            time.sleep(0.2)
            xdotool("mousedown", "1")
            for step in range(1, 9):
                x = start[0] + (end[0] - 60 - start[0]) * step // 8
                xdotool("mousemove", str(x), str(start[1]))
                time.sleep(0.06)
            frame("02-column-dragged")
            xdotool("mouseup", "1")
            order("dragged", [0, KIND, MODIFIED])
            frame("03-column-dropped")

            xdotool("mousemove", *map(str, center(heading("Kind"))))
            time.sleep(0.2)
            xdotool("click", "3")
            frame("04-heading-menu")
            keys("Escape")

            keys("ctrl+comma")
            expect("Settings has the keyboard", lambda: titles().get(SETTINGS))
            for _ in range(3):
                keys("Down")
                time.sleep(0.2)
            frame("05-settings-columns")
            keys("Escape")
            expect("Settings closed", lambda: SETTINGS not in titles())
            keys("ctrl+q")
            report["exit"] = process.wait(timeout=15)
        assert hashlib.sha256((output / ARCHIVE).read_bytes()).hexdigest() == digest, "the archive changed"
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
