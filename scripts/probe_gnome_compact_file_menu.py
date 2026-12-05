"""Exercise the Linux application File menu with real GNOME input."""

import json
import os
from pathlib import Path
import subprocess
import sys

import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from check_x11_archive_open_scroll import xdotool


MENU_SHORTCUTS = {"New archive…": "Ctrl+N", "Settings…": "Ctrl+Comma", "Undo": "Ctrl+Z"}


def visible(root, name):
    shortcut = MENU_SHORTCUTS.get(name)
    labels = {name, f"{name} {shortcut}"} if shortcut else {name}
    for node in walk(root):
        if node.name not in labels or not node.getState().contains(pyatspi.STATE_SHOWING):
            continue
        rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        if 0 <= rect.x < rect.x + rect.width <= 900 and 0 <= rect.y < rect.y + rect.height <= 660:
            return [rect.x, rect.y, rect.width, rect.height]
    return None


def desktop_point(rect):
    # This isolated session has one centered 900 × 660 client on a
    # 1440 × 900 output, with a 35-point GNOME window caption.
    x, y, width, height = rect
    return 269 + x + width // 2, 124 + y + height // 2


def menu_scrollbar(root, first_row):
    row_x, row_y, row_width, row_height = first_row
    for node in walk(root):
        if node.getRoleName() != "scroll bar":
            continue
        rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        if (abs(rect.x - (row_x + row_width)) <= 45 and abs(rect.y - row_y) <= 35
                and 0 < rect.width <= 40 and rect.height >= 4 * row_height):
            return [rect.x, rect.y, rect.width, rect.height]
    return None


def replay(app, archive, output, appearance, report):
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    environment = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    environment.pop("DISPLAY")
    trace = output / "wayland-client.log"
    title = f"{archive.name} — ArcForge" if archive else "ArcForge"
    desktop = pyatspi.Registry.getDesktop(0)
    with trace.open("wb") as log:
        program = subprocess.Popen([app, archive] if archive else [app], env=environment,
                                   stdout=log, stderr=subprocess.STDOUT)
        try:
            def window(expected):
                return next((data for name, data in window_state(trace).items()
                             if expected == name and data["keyboard_focus"]), None)

            wait("the mapped ArcForge workspace", lambda: any(
                visible(app_node, "File") for app_node in desktop
            ) and title in window_state(trace))
            if not window(title):
                # The nested shell can be in Activities after starting the
                # first window. Select its centered preview in the title area.
                # At normal size this still lands on blank window chrome.
                click((720, 130))
                report["selected_workspace_preview"] = True
            wait("focused archive workspace", lambda: window(title))
            if archive:
                xdotool("key", "--clearmodifiers", "--delay", "250", "Down", "Down", "Down", "Right", "Down")
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            root = wait("the zoomed workspace application", lambda: next((app_node
                for app_node in desktop if visible(app_node, "File") and visible(app_node, "More commands")), None))
            key("alt+f")
            first = wait("top of the File menu", lambda: visible(root, "New archive…"))
            assert visible(root, "Settings…") is None, "The test menu fits without scrolling"
            capture(output, "01-file-menu")

            bar = wait("the File popup scrollbar", lambda: menu_scrollbar(root, first))
            report["scrollbar_window_bounds"] = bar
            x, bottom = desktop_point([bar[0], bar[1] + bar[3] - 12, bar[2], 0])
            click((x, bottom))
            final = wait("the scrollbar to reveal Settings", lambda: visible(root, "Settings…"))
            capture(output, "02-pointer-revealed-settings")
            click(desktop_point(final))
            report["pointer_settings"] = wait("pointer opens focused Settings", lambda: window("ArcForge Settings"))
            key("Escape")
            wait("focus returned to the workspace", lambda: window(title))

            key("F10")
            report["reopened_at_top"] = wait("the first File entry after reopening", lambda: visible(root, "New archive…"))
            assert visible(root, "Settings…") is None
            key("Up")
            report["keyboard_revealed_settings"] = wait("keyboard reveals Settings", lambda: visible(root, "Settings…"))
            capture(output, "03-keyboard-revealed-settings")
            key("Right")
            wait("arrow switches to Edit", lambda: visible(root, "Undo"))
            key("Left")
            report["returned_to_file_top"] = wait("arrow returns to the first File item", lambda: visible(root, "New archive…"))
            assert visible(root, "Settings…") is None
            key("Up")
            wait("keyboard reveals Settings again", lambda: visible(root, "Settings…"))
            key("Return")
            report["keyboard_settings"] = wait("keyboard opens focused Settings", lambda: window("ArcForge Settings"))
            capture(output, "04-focused-settings")
            key("Escape")
            report["workspace_after"] = wait("focus restored after Settings", lambda: window(title))
            report["passed"] = True
        except AssertionError:
            report["visible_accessibility_names"] = sorted({node.name for node in walk(desktop)
                if node.name and node.getState().contains(pyatspi.STATE_SHOWING)})
            capture(output, "00-failure")
            raise
        finally:
            if program.poll() is None:
                program.terminate()
                program.wait(timeout=8)


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, archive, output = map(Path, sys.argv[1:4])
    source, appearance = sys.argv[4:]
    original = archive.read_bytes()
    output.mkdir()
    report = {"source": source, "appearance": appearance, "client_points": [900, 660],
              "requested_app_zoom": 2.4, "scenes": {}}
    try:
        for scene, fixture in [("empty", None), ("archive", archive)]:
            result = report["scenes"][scene] = {"passed": False}
            try:
                replay(app, fixture, output / scene, appearance, result)
            except Exception as error:
                result["error"] = str(error)
    finally:
        report["archive_unchanged"] = archive.read_bytes() == original
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"] and all(scene["passed"] for scene in report["scenes"].values()), report
