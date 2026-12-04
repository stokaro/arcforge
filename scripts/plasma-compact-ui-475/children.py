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


def compositor_bounds(log, surface):
    objects = re.findall(
        rf"get_xdg_surface\(new id xdg_surface[@#](\d+), wl_surface[@#]{surface}\)", log,
    )
    if not objects:
        return None
    roles = re.findall(
        rf"xdg_surface[@#]{objects[-1]}\.get_toplevel\(new id xdg_toplevel[@#](\d+)\)", log,
    )
    if not roles:
        return None
    bounds = re.findall(rf"xdg_toplevel[@#]{roles[-1]}\.configure_bounds\((\d+), (\d+)\)", log)
    return list(map(int, bounds[-1])) if bounds else None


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
        assert child["decoration_mode"] == 2, child

        def settled_buffer():
            frames = commits(read_trace(trace), surface)
            if frames and frames[-1]["destination"] is not None and frames[-1]["destination"] == frames[-1]["buffer"]:
                return frames

        try:
            frames = wait(title + " composed buffer", settled_buffer)
        except AssertionError:
            capture(output, f"{number:02d}-{name}-diagnostic")
            report[name] = {"surface": surface, "commits": commits(read_trace(trace), surface)}
            raise
        assert frames[-1]["destination"][0] >= 900 and frames[-1]["destination"][1] >= 660, frames
        capture(output, f"{number:02d}-{name}-open")
        xdotool("key", "Tab")

        def new_frame():
            frames_after_key = settled_buffer()
            return frames_after_key if frames_after_key and len(frames_after_key) > len(frames) else None

        frames_after_key = wait(title + " repaint after Tab", new_frame)
        log = read_trace(trace)
        requests = re.findall(rf"wl_surface[@#]{surface}\.frame\(new id wl_callback[@#](\d+)\)", log)
        assert any(re.search(rf"wl_callback[@#]{callback}\.done\(", log)
                   for callback in requests), (title, requests)
        capture(output, f"{number + 1:02d}-{name}-keyboard")
        report[name] = {
            "surface": surface,
            "commits": frames_after_key,
            "compositor_bounds": compositor_bounds(log, surface),
            "frames_before_key": len(frames),
            "callback_requests": len(requests),
        }
        if os.environ.get("ARCFORGE_CHECK_WORKAREA") == "1":
            maximum = report[name]["compositor_bounds"]
            assert maximum and all(maximum), (title, maximum)
            assert all(
                frame["destination"] and frame["buffer"] == frame["destination"]
                and all(value <= limit for value, limit in zip(frame["destination"], maximum, strict=True))
                for frame in frames_after_key
            ), report[name]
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
    assert os.environ.get("XDG_CURRENT_DESKTOP") == "KDE"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-plasma"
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
