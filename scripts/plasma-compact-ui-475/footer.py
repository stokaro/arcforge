"""Check Files and status layout with real zoom and pointer events on Plasma Wayland."""

import json
import os
from pathlib import Path
import subprocess
import sys

import pyatspi

from window_origin import origin

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool


FILES_ACTIONS = {
    "Pin Folder to Sidebar": True,
    "Unpin Folder": False,
    "Rename Pinned Folder": False,
    "Move Location Up": False,
    "Move Location Down": False,
}
MENU_ROLES = {"menu item", "check menu item", "radio menu item", "menu"}
BUTTON_ROLES = {"button", "push button", "toggle button", "check box"}


def bounds(node):
    rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    return [rect.x, rect.y, rect.width, rect.height]


def find(root, name, roles):
    return next((node for node in walk(root)
                 if node.name == name and node.getRoleName() in roles), None)


def right(rect):
    return rect[0] + rect[2]


def bottom(rect):
    return rect[1] + rect[3]


def run(app, fixture, output, appearance, report):
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    home = output / "home"
    for directory in ("Desktop", "Documents", "Downloads"):
        (home / directory).mkdir(parents=True)
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    title = fixture.name if fixture else "ArcForge"
    args = [app, fixture] if fixture else [app]
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    with trace.open("wb") as log:
        process = subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            report["window"] = wait(f"keyboard focus in {title}", lambda: next((window
                for name, window in window_state(trace).items() if title in name and window["keyboard_focus"]), None))
            assert report["window"]["decoration_mode"] == 2, report["window"]
            root = wait("ArcForge in the accessibility tree", lambda: next((application
                for application in desktop if application.name.casefold() == "arcforge"), None))
            if fixture:
                xdotool("key", "--clearmodifiers", "--delay", "250", "Down", "Down", "Down", "Right", "Down")
            xdotool("mousemove", "1205", "430")
            capture(output, "01-default-zoom")
            report["direct_accessibility"] = [(node.name, node.getRoleName())
                                              for node in walk(root) if "Pin" in node.name or "Refresh" in node.name]
            wide_pin = wait("the direct Pin Folder button", lambda: find(root, "Pin Folder to Sidebar", BUTTON_ROLES))
            report["default_pin"] = bounds(wide_pin)
            refresh = wait("the direct Refresh folder button", lambda: find(root, "Refresh folder", BUTTON_ROLES))
            commands = {"Refresh Folder": refresh.getState().contains(pyatspi.STATE_SENSITIVE), **FILES_ACTIONS}
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            capture(output, "02-compact-files-and-status")

            label_roles = {"text", "label", "static", "paragraph", "table row", "list item"}
            actions = wait("Files actions", lambda: find(root, "Files actions", BUTTON_ROLES))
            search = wait("Search Files", lambda: find(root, "Search Files", {"entry", "text"}))
            # The first location fits at 2.4×. Later rows can extend past the list's clip.
            desktop_row = wait("first Files location", lambda: next((node for node in walk(root)
                if node.name.split("\n", 1)[0].split("/")[-1] in ("Home", "Desktop")
                and node.getRoleName() in label_roles), None))
            report["first_location"] = desktop_row.name.split("\n", 1)[0]
            status_prefix = "Previewed 7782 bytes" if fixture else "Open an archive or drop one file"
            status = wait("the status message", lambda: next((node for node in walk(root)
                if node.name.startswith(status_prefix) and node.getRoleName() in label_roles), None))
            version = wait("the version label", lambda: next((node for node in walk(root)
                if node.name.startswith("ArcForge 0.1.0") and node.getRoleName() in label_roles), None))
            observed = {key: bounds(node) for key, node in (
                ("desktop", desktop_row), ("search", search), ("actions", actions),
                ("status", status), ("version", version),
            )}
            report["bounds"] = observed
            assert 0 < bottom(observed["desktop"]) <= observed["search"][1], observed
            assert bottom(observed["search"]) <= observed["actions"][1], observed
            assert right(observed["search"]) <= 116 and right(observed["actions"]) <= 116, observed
            assert right(observed["status"]) <= observed["version"][0], observed
            assert right(observed["version"]) <= 900, observed
            assert abs(observed["status"][1] - observed["version"][1]) <= 3, observed
            assert bottom(observed["actions"]) < observed["status"][1], observed
            assert 0 < 660 - bottom(observed["status"]) <= 30, observed
            x, y, width, height = observed["actions"]
            left, top = origin(trace, report["window"]["surface"])
            report["client_origin"] = [left, top]
            point = [left + x + width // 2, top + y + height // 2]
            report["files_actions_click"] = point
            click(point)

            def menu_state():
                entries = {node.name: node.getState().contains(pyatspi.STATE_SENSITIVE)
                           for node in walk(root) if node.getRoleName() in MENU_ROLES and node.name in commands}
                return entries if len(entries) == len(commands) else None

            actions = wait("all six compact Files commands", menu_state)
            capture(output, "03-files-actions")
            report["files_actions"] = actions
            assert actions == commands, (actions, commands)
            xdotool("key", "Escape")
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


def main():
    assert os.environ.get("XDG_CURRENT_DESKTOP") == "KDE"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-plasma"
    app, fixture, output = map(Path, sys.argv[1:4])
    source, appearance = sys.argv[4:]
    original = fixture.read_bytes()
    output.mkdir()
    report = {"source": source, "appearance": appearance, "requested_client_size": [900, 660],
              "requested_ui_zoom": 2.4, "scenes": {}}
    try:
        for name, archive in (("empty", None), ("archive", fixture)):
            scene = report["scenes"][name] = {"passed": False}
            try:
                run(app, archive, output / name, appearance, scene)
                scene["passed"] = True
            except Exception as error:
                scene["error"] = str(error)
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"], "The original fixture changed"
    assert all(scene["passed"] for scene in report["scenes"].values()), report


if __name__ == "__main__":
    main()
