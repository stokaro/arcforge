"""Verify that the central startup controls fit inside the compact workspace."""

import json
import os
from pathlib import Path
import subprocess
import sys

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool
from probe_gnome_compact_file_menu import visible


STARTUP_LABELS = ("Drop an archive here to open", "Open archive…", "New Archive…")


def startup_bounds(root):
    toolbar = visible(root, "More commands")
    footer = visible(root, "ArcForge 0.1.0-dev")
    if not toolbar or not footer:
        return None
    bounds = {name: visible(root, name) for name in STARTUP_LABELS}
    if not all(bounds.values()):
        return None
    top = toolbar[1] + toolbar[3]
    bottom = footer[1]
    for x, y, width, height in bounds.values():
        if not (120 < x < x + width < 780 and top <= y < y + height <= bottom):
            return None
        top = y + height
    return {"startup_controls": bounds, "toolbar_bottom": toolbar[1] + toolbar[3], "footer_top": bottom}


def main():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, output = map(Path, sys.argv[1:3])
    source, appearance = sys.argv[3:]
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source_commit": source, "appearance": appearance, "requested_client_size": [900, 660],
              "app_zoom": 2.4, "passed": False}
    with trace.open("wb") as log:
        process = subprocess.Popen([app], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            report["window"] = wait("focused empty ArcForge", lambda: next((state for name, state
                in window_state(trace).items() if name == "ArcForge" and state["keyboard_focus"]), None))
            root = wait("ArcForge accessible controls", lambda: next(
                (node for node in desktop if visible(node, "File") and visible(node, "More commands")), None))
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            wait("the expanded app zoom", lambda: (rect := visible(root, "More commands")) and rect[3] > 60)
            report.update(wait("both startup actions between toolbar and footer", lambda: startup_bounds(root)))
            action_nodes = {
                node.name for node in walk(root)
                if node.getState().contains(pyatspi.STATE_FOCUSABLE)
                and node.getState().contains(pyatspi.STATE_SHOWING)
            }
            assert set(STARTUP_LABELS[1:]) <= action_nodes, "Both startup actions must be keyboard focusable"
            capture(output, "01-compact-empty-workspace")
            report["passed"] = True
        except AssertionError as error:
            report["error"] = str(error)
            report["observed_bounds"] = {
                name: visible(desktop, name) for name in (*STARTUP_LABELS, "More commands", "ArcForge 0.1.0-dev")
            }
            capture(output, "00-failure")
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)


if __name__ == "__main__":
    main()
