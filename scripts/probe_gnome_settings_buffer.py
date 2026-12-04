"""Compare the composed Settings buffer with its Wayland destination at 1× OS scale."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys

from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool


EVENT = re.compile(r"(\w+)@(\d+)\.(\w+)\((.*)\)$")
OBJECT = re.compile(r"(wp_viewport|wl_surface|wl_buffer)@(\d+)")


def commits(trace, target):
    viewports = {}
    buffers = {}
    destination = None
    buffer = None
    attached = False
    commits = []
    for line in trace.splitlines():
        if not (event := EVENT.search(line)):
            continue
        kind, ident, request, args = event.groups()
        objects = dict(OBJECT.findall(args))
        if request == "create_surface" and objects.get("wl_surface") == target:
            # Wayland can reuse an object ID after destroying its surface.
            # Keep only the commits from the current lifetime of this ID.
            destination = buffer = None
            attached = False
            commits.clear()
        elif request == "get_viewport" and "wp_viewport" in objects:
            viewports[objects["wp_viewport"]] = objects["wl_surface"]
        elif request == "create_buffer" and "wl_buffer" in objects:
            buffers[objects["wl_buffer"]] = [int(value) for value in args.split(", ")[2:4]]
        elif kind == "wp_viewport" and request == "set_destination" and viewports.get(ident) == target:
            destination = [int(value) for value in args.split(", ")]
        elif kind == "wl_surface" and ident == target and request == "attach":
            buffer = buffers.get(objects.get("wl_buffer"))
            attached = True
        elif kind == "wl_surface" and ident == target and request == "commit" and attached:
            commits.append({"buffer": buffer, "destination": destination})
            attached = False
    return commits


def run(app, fixture, output, appearance, mode, report):
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
    }) + "\n")
    env = {
        **os.environ,
        "ARCFORGE_PORTABLE_HOME": str(portable),
        "ARCFORGE_PROBE_SETTINGS_BUFFER": mode,
        "WAYLAND_DEBUG": "client",
    }
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"

    def focused(title):
        return next((state for name, state in window_state(trace).items()
                     if title in name and state["keyboard_focus"]), None)

    with trace.open("wb") as log:
        process = subprocess.Popen([app, fixture], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            wait("workspace focus", lambda: focused(fixture.name))
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            capture(output, "01-zoomed-workspace")
            xdotool("key", "--clearmodifiers", "ctrl+comma")
            settings = wait("Settings focus", lambda: focused("ArcForge Settings"))
            report["settings"] = settings
            def configured():
                trace_text = trace.read_text(errors="replace")
                return any(
                    "ARC_SETTINGS resize event" in line and "height: 833" in line
                    for line in trace_text.splitlines()
                )

            wait("the compositor's reduced Settings height", configured)
            capture(output, "02-settings-open")
            xdotool("key", "Tab")
            capture(output, "03-settings-with-keyboard-focus")
            events = trace.read_text(errors="replace")
            report["commits"] = commits(events, settings["surface"])
            report["diagnostics"] = [line for line in events.splitlines() if line.startswith("ARC_SETTINGS ")]
            assert report["commits"], "No committed Settings buffers in the trace"
            latest = report["commits"][-1]
            assert latest["destination"] and latest["buffer"], latest
            # This replay is deliberately 1× at the compositor, independently of app zoom.
            report["buffer_matches_destination"] = latest["buffer"] == latest["destination"] == [1200, 833]
            xdotool("key", "--clearmodifiers", "Escape")
            wait("workspace focus after closing Settings", lambda: focused(fixture.name))
            report["restored_workspace_focus"] = True
        finally:
            process.terminate()
            process.wait(timeout=8)


def main():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, fixture, output = map(Path, sys.argv[1:4])
    source, appearance = sys.argv[4:]
    original = fixture.read_bytes()
    output.mkdir()
    report = {"source": source, "appearance": appearance, "ui_zoom": 2.4, "scenes": {}}
    try:
        for mode in ("observe", "paint-on-child-redraw"):
            scene = report["scenes"][mode] = {}
            try:
                run(app, fixture, output / mode, appearance, mode, scene)
            except Exception as error:
                scene["error"] = str(error)
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"]
    candidate = report["scenes"]["paint-on-child-redraw"]
    assert candidate.get("buffer_matches_destination") and candidate.get("restored_workspace_focus"), report


if __name__ == "__main__":
    main()
