"""Exercise Outline column sort, resize, and reload with real Wayland input."""

import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, wait, window_state


APPLICATION, OUTPUT, SOURCE, APPEARANCE, SCALE = sys.argv[1:]
OUTPUT = Path(OUTPUT).resolve()
SCALE = int(SCALE)
POINTER = re.compile(r"wl_pointer[@#](\d+)\.(enter|leave|motion)\((.*)\)$")
FOLDER = "Maple"
ROOT_NAMES = ("Amber.txt", "Maple", "Topaz.txt")
CHILD_NAMES = ("Birch.txt", "Cedar", "Willow.txt")
ASCENDING = ["Amber.txt", FOLDER, *CHILD_NAMES, "Topaz.txt"]
DESCENDING = ["Topaz.txt", FOLDER, *reversed(CHILD_NAMES), "Amber.txt"]
FOLDERS_FIRST = [FOLDER, "Cedar", "Willow.txt", "Birch.txt", "Topaz.txt", "Amber.txt"]


def pointer_position(trace, surface):
    pointers = set()
    position = None
    for line in trace.read_text(errors="replace").splitlines():
        if not (event := POINTER.search(line)):
            continue
        pointer, command, args = event.groups()
        values = args.split(", ")
        if command == "leave":
            pointers.discard(pointer)
        elif command == "enter":
            if values[1].removeprefix("wl_surface").lstrip("@#") == surface:
                pointers.add(pointer)
            else:
                pointers.discard(pointer)
        if pointer in pointers:
            position = tuple(map(float, values[-2:]))
    return position if pointers else None


def mouse(*args):
    subprocess.run(["xdotool", *map(str, args)], check=True, timeout=8)


def click(point, button=1):
    mouse("mousemove", *point, "sleep", 0.13, "mousedown", button,
          "sleep", 0.1, "mouseup", button)


def rect(node):
    bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    return bounds.x, bounds.y, bounds.width, bounds.height


def showing(root, name, role=None):
    return next((node for node in walk(root) if node.name == name and
                 (role is None or node.getRoleName() == role) and
                 node.getState().contains(pyatspi.STATE_SHOWING)), None)


def client_origin(trace, surface):
    offsets = []
    anchors = ((550, 320), (572, 343)) if SCALE == 2 else ((690, 388), (722, 418))
    for x, y in anchors:
        mouse("mousemove", 5, 150, "sleep", 0.2)
        previous = pointer_position(trace, surface)
        mouse("mousemove", x * SCALE, y * SCALE, "sleep", 0.15)

        def changed():
            current = pointer_position(trace, surface)
            return current if current != previous else None

        position = wait("pointer event received by the ArcForge client", changed)
        offsets.append((round(x - position[0]), round(y - position[1])))
    assert all(abs(a - b) <= 1 for a, b in zip(*offsets)), offsets
    return offsets[0]


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ["XDG_SESSION_TYPE"] == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    settings = profile / "settings.json"
    settings.write_text(json.dumps({
        "appearance": APPEARANCE, "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290}, "folders_first": False,
    }) + "\n")
    fixture = OUTPUT / "ColumnDemo.zip"
    with ZipFile(fixture, "x") as archive:
        for name in ("Topaz.txt", "Maple/Willow.txt", "Maple/Cedar/Hidden.txt",
                     "Maple/Birch.txt", "Amber.txt"):
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"Column demo for {name}\n")
    before = fixture.read_bytes()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    desktop = pyatspi.Registry.getDesktop(0)
    process = None
    report = {"status": "failed", "source_commit": SOURCE, "appearance": APPEARANCE,
              "desktop": os.environ["XDG_CURRENT_DESKTOP"], "architecture": platform.machine(),
              "display_scale": SCALE, "input": "XTEST to nested Wayland", "orders": {}}

    def launch(index):
        nonlocal process
        trace = OUTPUT / f"wayland-{index}.log"
        with trace.open("wb") as log:
            process = subprocess.Popen([APPLICATION, fixture], env=env, stdout=log, stderr=subprocess.STDOUT)
        root = wait("archive accessibility tree", lambda: next(
            (app for app in desktop if showing(app, "Name", "column header") and
             showing(app, "Amber.txt")), None))
        title = f"{fixture.name} — ArcForge"
        state = wait("native ArcForge surface", lambda: window_state(trace).get(title))
        if not state["keyboard_focus"]:
            click((720 * SCALE, 135 * SCALE))
            wait("native keyboard focus", lambda: window_state(trace).get(title, {}).get("keyboard_focus"))
        capture(OUTPUT, f"00-open-{index}")
        return root, client_origin(trace, state["surface"]), trace, state["surface"]

    def read_settings():
        try:
            return json.loads(settings.read_text())
        except (FileNotFoundError, json.JSONDecodeError):
            return {}

    try:
        root, origin, trace, surface = launch(1)

        def name_header():
            return showing(root, "Name", "column header")

        unit = rect(name_header())[3] / 27
        assert 0.85 <= unit <= 2.15, unit
        report["accessibility_units_per_point"] = unit

        def point(x, y):
            return (round((origin[0] + x / unit) * SCALE), round((origin[1] + y / unit) * SCALE))

        def center(node):
            x, y, w, h = rect(node)
            return point(x + w * 0.35, y + h / 2)

        def width(name):
            return rect(showing(root, name, "column header"))[2] / unit

        def ordered_entries(expected):
            limit = rect(name_header())[1]
            rows = {}
            for node in walk(root):
                if node.name in expected and node.getState().contains(pyatspi.STATE_SHOWING):
                    x, y, w, h = rect(node)
                    if h > 0 and y > limit:
                        if node.name not in rows or x < rows[node.name][0]:
                            rows[node.name] = (x, y)
            return sorted(rows, key=lambda name: rows[name][1])

        def check_order(label, expected):
            def order():
                current = ordered_entries(expected)
                report["last_observed_order"] = current
                return current if current == expected else None

            report["orders"][label] = wait(label, order)

        for name in ROOT_NAMES:
            wait(f"initial root row {name}", lambda: showing(root, name))
        folder_point = center(showing(root, FOLDER))
        mouse("mousemove", 5, 150, "sleep", 0.2)
        mouse("mousemove", *folder_point)

        def own_folder_pointer():
            position = pointer_position(trace, surface)
            if position is None:
                return False
            screen = tuple(round((offset + value) * SCALE)
                           for offset, value in zip(origin, position))
            return all(abs(a - b) <= 3 for a, b in zip(screen, folder_point))

        wait("pointer delivered to the Maple row", own_folder_pointer)
        click(folder_point)
        wait("Maple selected before expanding", lambda: showing(root, FOLDER).getState().contains(
            pyatspi.STATE_SELECTED))
        mouse("key", "--clearmodifiers", "Right")
        wait("expanded Maple", lambda: showing(root, "Birch.txt"))
        click(center(name_header()))
        check_order("Name ascending", ASCENDING)
        click(center(name_header()))
        check_order("Name descending", DESCENDING)
        click(center(name_header()), 3)
        option = wait("Folders First in the column menu", lambda: showing(root, "Folders First"))
        assert showing(root, "Auto Size Columns"), "Wrong context menu"
        capture(OUTPUT, "01-column-menu")
        click(center(option))
        wait("saved Folders First", lambda: read_settings().get("folders_first"))
        check_order("Folders First descending", FOLDERS_FIRST)
        capture(OUTPUT, "02-folders-first")

        x, y, w, h = rect(name_header())
        boundary = point(x + w + 4 * unit, y + h / 2)
        start = width("Name")
        report["name_width_before_points"] = start
        mouse("mousemove", *boundary, "sleep", 0.18, "mousedown", 1, "sleep", 0.12)
        try:
            for step in (16, 32, 48, 64):
                mouse("mousemove", boundary[0] + step * SCALE, boundary[1], "sleep", 0.09)
        finally:
            mouse("mouseup", 1)

        def persisted_resize():
            values = read_settings()
            widths = values.get("archive_column_widths", [])
            return widths[0] if widths and not values.get("auto_size_columns", True) else None

        saved = wait("dragged column width saved and auto size off", persisted_resize)
        end = wait("rendered manual column width", lambda: width("Name") if width("Name") > start + 48 else None)
        assert abs(end - start - 64) <= 5, (start, end, saved)
        check_order("Folders First after resize", FOLDERS_FIRST)
        report["name_width_after_points"] = end
        report["saved_name_width_points"] = saved
        capture(OUTPUT, "03-manual-width")
        # The settings write has finished. The nested KWin session disables global shortcuts.
        process.terminate()
        process.wait(timeout=10)
        report["restart"] = "terminate after persisted settings write, then relaunch"
        root, origin, reopen_trace, _ = launch(2)
        restored = width("Name")
        assert abs(restored - end) <= 2, (restored, end)
        assert persisted_resize() == saved and read_settings()["folders_first"]
        def folders_before_files():
            entries = ordered_entries(ROOT_NAMES)
            return entries if len(entries) == len(ROOT_NAMES) and entries[0] == FOLDER else None

        report["orders"]["Folders First after relaunch"] = wait("restored Folders First", folders_before_files)
        report["restored_name_width_points"] = restored
        capture(OUTPUT, "04-after-relaunch")
        for wire in (trace, reopen_trace):
            contents = wire.read_text(errors="replace")
            assert (f".set_buffer_scale({SCALE})" in contents or
                    f".preferred_scale({120 * SCALE})" in contents or
                    (SCALE == 1 and ".preferred_scale(" not in contents)), "Unexpected client scale"
        report["status"] = "passed"
    finally:
        report["archive_unchanged"] = fixture.read_bytes() == before
        (OUTPUT / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        if process and process.poll() is None:
            process.terminate()
            process.wait(timeout=8)
    assert report["archive_unchanged"]


if __name__ == "__main__":
    run()
