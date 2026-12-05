import ctypes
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
settings = out / "settings"
settings.mkdir()
(settings / "settings.json").write_text(json.dumps({
    "appearance": "light",
    "favorites_visible": True,
    "inspector_visible": True,
    "window": {"width": 1180, "height": 690},
}))
env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WAYLAND_DEBUG": "client"}
env.pop("DISPLAY", None)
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

def pane_key(reverse=False):
    # xdotool's keysym mapping on this Xvfb attached Alt to F6. Send the
    # evdev keycodes seen in the Wayland trace through the outer X11 session.
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    xtest.XTestFakeKeyEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
    display = x11.XOpenDisplay(None)
    assert display, "The outer X11 display is unavailable"
    try:
        if reverse:
            assert xtest.XTestFakeKeyEvent(display, 42 + 8, 1, 0)
        assert xtest.XTestFakeKeyEvent(display, 64 + 8, 1, 20)
        assert xtest.XTestFakeKeyEvent(display, 64 + 8, 0, 20)
        if reverse:
            assert xtest.XTestFakeKeyEvent(display, 42 + 8, 0, 20)
        x11.XSync(display, 0)
    finally:
        x11.XCloseDisplay(display)


def capture(name):
    subprocess.run(["import", "-window", "root", str(out / name)], check=True, timeout=8)


trace = out / "app.log"
with trace.open("w") as log:
    app = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=log)
    try:
        root = wait("Guide.txt in the ArcForge archive table", lambda: next(
            (application for application in desktop if search(application, "Guide.txt")),
            None,
        ))
        assert search(root, "Notes.txt")
        wait("the visible Files panel", lambda: search(root, "Search Files"))
        subprocess.run(["xdotool", "mousemove", "600", "380", "click", "1"], check=True)
        wait("Wayland keyboard enters the archive surface", lambda: any(
            state["keyboard_focus"] for title, state in window_state(trace).items()
            if "FilesDemo.zip" in title))
        capture("00-foreground.png")
        # Verify the compositor passes window keyboard input before testing F6.
        keys("alt+v")
        wait("View > Focus Next Pane", lambda: any(
            (node.name or "").startswith("Focus Next Pane") for node in walk(root)))
        keys("Escape")
        capture("00-foreground.png")
        pane_key()
        wait("Inspector focus", lambda: next((node for node in walk(root)
             if node.name == "Inspector" and node.getState().contains(pyatspi.STATE_FOCUSED)), None))
        capture("01-inspector.png")
        keys("Down")
        assert not search(root, "Guide.txt").getState().contains(pyatspi.STATE_SELECTED)
        pane_key()
        wait("focused Files filter", lambda: any(
            node.name == "Search Files" and node.getState().contains(pyatspi.STATE_FOCUSED)
            for node in walk(root)))
        keys("n", "e", "e", "d", "l", "e")
        field = wait("focused Files filter", lambda: search(root, "Search Files"))
        wait("typed Files filter text", lambda: field.queryText().getText(0, -1) == "needle")
        assert field.getState().contains(pyatspi.STATE_FOCUSED)
        assert search(root, "Guide.txt") and search(root, "Notes.txt")
        capture("02-files.png")
        pane_key(reverse=True)
        wait("Inspector focus on reverse cycle", lambda: any(
            node.name == "Inspector" and node.getState().contains(pyatspi.STATE_FOCUSED)
            for node in walk(root)))
        pane_key(reverse=True)
        wait("archive contents focus on reverse cycle", lambda: any(
            node.name == "Archive contents" and node.getState().contains(pyatspi.STATE_FOCUSED)
            for node in walk(root)))
        keys("Down")
        wait("selected first row", lambda: any(
            node.name == "Guide.txt" and node.getState().contains(pyatspi.STATE_SELECTED)
            for node in walk(root)))
        capture("03-archive.png")
        keys("alt+v")
        previous = wait("View > Focus Previous Pane", lambda: next((
            node for node in walk(root) if (node.name or "").startswith("Focus Previous Pane")
        ), None))
        assert any((node.name or "").startswith("Focus Next Pane") for node in walk(root))
        capture("04-view-menu.png")
        previous.queryAction().doAction(0)
        wait("Files focus after the View command", lambda: any(
            node.name == "Search Files" and node.getState().contains(pyatspi.STATE_FOCUSED)
            for node in walk(root)))
        assert Path(fixture).read_bytes() == original
        (out / "replay.json").write_text(json.dumps({
            "status": "passed", "product_commit": source, "desktop": "Plasma Wayland",
            "query": "needle", "view_menu": "previous-pane-focuses-files",
        }, indent=2))
    except BaseException:
        capture("failure.png")
        raise
    finally:
        app.terminate()
        app.wait(timeout=10)
