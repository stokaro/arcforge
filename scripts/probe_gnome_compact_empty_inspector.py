"""Measure the empty Inspector on the actual composited GNOME Wayland desktop."""

import json
import os
from pathlib import Path
import subprocess
import sys

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool


def inspector_hint(desktop, text):
    root = next((node for node in desktop if node.name == "arcforge"), None)
    if root is None:
        return None
    for node in walk(root):
        if node.name != text:
            continue
        rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        if rect.x > 500 and rect.x + rect.width <= 916 and rect.height > 0:
            return dict(text=node.name, bounds=[rect.x, rect.y, rect.width, rect.height])
    return None


def main():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, output = map(Path, sys.argv[1:3])
    source, appearance = sys.argv[3:]
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    desktop = pyatspi.Registry.getDesktop(0)
    trace = output / "wayland-client.log"
    report = {"source": source, "appearance": appearance}
    with trace.open("wb") as log:
        process = subprocess.Popen([app], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            report["window"] = wait("keyboard focus in the empty ArcForge window",
                                    lambda: next((window for name, window in window_state(trace).items()
                                                  if "ArcForge" in name and window["keyboard_focus"]), None))
            xdotool("mousemove", "1205", "430")
            report["before"] = wait("the regular Inspector hint", lambda: inspector_hint(
                desktop, "Previews and file details appear here."))
            capture(output, "01-default")
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            report["after"] = wait("the compact Inspector hint", lambda: inspector_hint(desktop, "No archive"))
            capture(output, "02-compact")
        except Exception as error:
            report["error"] = str(error)
            capture(output, "03-failure")
            raise
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
