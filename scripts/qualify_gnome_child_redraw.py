"""Verify that fully covering Wayland children repaint and return keyboard focus."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys

from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool
from probe_gnome_settings_buffer import commits


def read_trace(path):
    return path.read_text(errors="replace")


def run(app, fixture, output, appearance, report):
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
    }) + "\n")
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"

    def focused(title):
        return next((state for name, state in window_state(trace).items()
                     if title in name and state["keyboard_focus"]), None)

    def verify_child(name, title, number):
        child = wait(title + " keyboard focus", lambda: focused(title))
        surface = child["surface"]

        def settled_buffer():
            frames = commits(read_trace(trace), surface)
            if not frames:
                return None
            current = frames[-1]
            destination = current["destination"]
            if not destination or current["buffer"] != destination:
                return None
            # Mutter may send a second, smaller configure after the new
            # toplevel activates. The visible work area is the invariant.
            width, height = destination
            if 900 <= width <= 1440 and 660 <= height <= 868:
                return frames
            return None

        try:
            frames = wait(title + " composed buffer", settled_buffer)
        except AssertionError:
            capture(output, f"{number:02d}-{name}-diagnostic")
            report[name] = {"surface": surface, "commits": commits(read_trace(trace), surface)}
            raise
        capture(output, f"{number:02d}-{name}-open")
        frames = wait(title + " buffer immediately before keyboard input", settled_buffer)
        report[name] = {"surface": surface, "commits": frames, "frames_before_key": len(frames)}
        xdotool("key", "Tab")

        def new_frame():
            frames_after_key = settled_buffer()
            return frames_after_key if frames_after_key and len(frames_after_key) > len(frames) else None

        try:
            frames_after_key = wait(title + " repaint after Tab", new_frame)
        finally:
            log = read_trace(trace)
            report[name]["commits"] = commits(log, surface)
        assert all(
            frame["destination"] and frame["destination"][0] <= 1440 and frame["destination"][1] <= 868
            for frame in frames_after_key
        ), frames_after_key
        requests = re.findall(rf"wl_surface@{surface}\.frame\(new id wl_callback@(\d+)\)", log)
        assert any(re.search(rf"wl_callback@{callback}\.done\(", log)
                   for callback in requests), (title, requests)
        capture(output, f"{number + 1:02d}-{name}-keyboard")
        report[name] = {
            "surface": surface,
            "commits": frames_after_key,
            "frames_before_key": len(frames),
            "callback_requests": len(requests),
        }
        xdotool("key", "Escape")
        wait("workspace keyboard focus after closing " + title, lambda: focused(fixture.name))
        report[name]["restored_workspace_focus"] = True

    with trace.open("wb") as log:
        process = subprocess.Popen([app, fixture], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            wait("workspace keyboard focus", lambda: focused(fixture.name))
            xdotool("key", "--clearmodifiers", "--delay", "250", "Down", "Down", "Down", "Right", "Down")
            xdotool("key", "--clearmodifiers", "--repeat", "14", "--delay", "110", "ctrl+equal")
            capture(output, "01-zoomed-workspace")
            xdotool("key", "ctrl+comma")
            verify_child("settings", "ArcForge Settings", 2)
            xdotool("key", "space")
            verify_child("preview", "Color-study.png", 4)
            capture(output, "06-restored-workspace")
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
    report = {"source": source, "appearance": appearance, "ui_zoom": 2.4}
    try:
        run(app, fixture, output, appearance, report)
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"]


if __name__ == "__main__":
    main()
