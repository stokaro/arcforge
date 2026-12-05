import json
import os
from pathlib import Path
import subprocess
import sys
import time

import pyatspi

from check_wayland_window_captions import window_state

application, fixture, output, source = sys.argv[1:]
out = Path(output)
out.mkdir()
desktop = pyatspi.Registry.getDesktop(0)
original = Path(fixture).read_bytes()

def walk(node, depth=0):
    yield node
    if depth < 12:
        for index in range(min(node.childCount, 200)):
            try:
                child = node.getChildAtIndex(index)
                if child is not None:
                    yield from walk(child, depth + 1)
            except (RuntimeError, LookupError):
                continue


def search(root, title):
    return next((node for node in walk(root) if node.name == title), None)


def wait(description, predicate):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        if result := predicate():
            return result
        time.sleep(0.10)
    raise AssertionError(f"Timed out waiting for {description}")


def keys(*names):
    subprocess.run(["xdotool", "key", "--clearmodifiers", *names], check=True)

def guide_selected(root):
    # The Inspector repeats the selected basename as a heading.
    return any(node.name == "Guide.txt" and node.getState().contains(pyatspi.STATE_SELECTED)
               for node in walk(root))


def check_item(root, name, role, checked=None):
    item = wait(name, lambda: next((node for node in walk(root)
        if node.name == name or (node.name or "").startswith(name + " ")), None))
    assert item.getRole() == role, (name, item.getRoleName())
    if checked is not None:
        assert item.getState().contains(pyatspi.STATE_CHECKED) == checked, (
            name, item.getState().getStates()
        )
    return item


def replay(appearance):
    scene = out / appearance
    scene.mkdir()
    settings = scene / "settings"
    settings.mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "favorites_visible": True,
        "inspector_visible": True,
        "window": {"width": 1180, "height": 690},
    }))
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WAYLAND_DEBUG": "client", "RUST_BACKTRACE": "1"}
    env.pop("DISPLAY", None)
    trace = scene / "app.log"

    def capture(name):
        subprocess.run(["import", "-window", "root", str(scene / name)], check=True, timeout=8)

    with trace.open("w") as log:
        process = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=log)
        try:
            root = wait("Guide.txt in the archive table", lambda: next(
                (program for program in desktop if search(program, "Guide.txt")), None
            ))
            wait("Files search", lambda: search(root, "Search Files"))
            subprocess.run(["xdotool", "mousemove", "600", "380", "click", "1"], check=True)
            wait("native Wayland keyboard focus", lambda: any(
                state["keyboard_focus"] for title, state in window_state(trace).items()
                if "FilesDemo.zip" in title
            ))
            keys("Down")
            wait("selected first row", lambda: guide_selected(root))
            keys("alt+v")
            files = check_item(root, "Files pane", pyatspi.ROLE_CHECK_MENU_ITEM, True)
            check_item(root, "Info and preview", pyatspi.ROLE_CHECK_MENU_ITEM, True)
            outline = check_item(root, "Outline", pyatspi.ROLE_RADIO_MENU_ITEM, True)
            accessible_name = outline.name
            assert "Ctrl+" in accessible_name, accessible_name
            check_item(root, "Open Preview Window", pyatspi.ROLE_MENU_ITEM)
            capture("01-view-checked.png")
            assert files.queryAction().doAction(0)
            wait("Files hidden after menu action", lambda: search(root, "Search Files") is None)
            keys("alt+v")
            files = check_item(root, "Files pane", pyatspi.ROLE_CHECK_MENU_ITEM, False)
            check_item(root, "Info and preview", pyatspi.ROLE_CHECK_MENU_ITEM, True)
            capture("02-view-files-off.png")
            assert files.queryAction().doAction(0)
            wait("Files restored", lambda: search(root, "Search Files"))
            wait("selected row after pane layout and accessibility settle", lambda: guide_selected(root))
            assert Path(fixture).read_bytes() == original
            (scene / "replay.json").write_text(json.dumps({
                "status": "passed", "product_commit": source,
                "desktop": os.environ["ARCFORGE_PROBE_DESKTOP"],
                "appearance": appearance, "window": [1180, 690],
                "files": [True, False, True], "inspector": True, "outline": True,
                "outline_accessible_name": accessible_name,
            }, indent=2))
        except BaseException:
            capture("failure.png")
            raise
        finally:
            process.terminate()
            process.wait(timeout=10)


for theme in ("light", "dark"):
    replay(theme)
