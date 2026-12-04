"""Replay normal and compact ArcForge windows on a scaled GNOME Wayland seat."""

import csv
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import time

from check_wayland_window_captions import capture, wait, window_state
from check_x11_archive_open_scroll import xdotool


DISPLAY_SCALE = 2


def visible_labels(output, appearance, size):
    width, height = size
    margin = 30
    left = max(0, (1440 - width) // 2 - margin) * DISPLAY_SCALE
    top = max(0, (900 - height) // 2 - 55) * DISPLAY_SCALE
    crop_width = (width + margin * 2) * DISPLAY_SCALE
    crop_height = (height + 95) * DISPLAY_SCALE
    crop = f"{crop_width}x{crop_height}+{left}+{top}"
    original = output / "last-frame.png"
    subprocess.run(["import", "-window", "root", str(original)], check=True, timeout=6)
    # Limit OCR to the centered client. Keep the published desktop frames untouched.
    adjust = ["-negate"] if appearance == "dark" else []
    region = subprocess.check_output([
        "convert", str(original), "-crop", crop, "+repage", "-colorspace", "gray",
        *adjust, "png:-",
    ], timeout=6)
    rows = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=region,
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True, timeout=8,
    ).stdout.decode()
    return [(
        row["text"],
        left + int(row["left"]) + int(row["width"]) // 2,
        top + int(row["top"]) + int(row["height"]) // 2,
    ) for row in csv.DictReader(rows.splitlines(), delimiter="\t") if row["text"]]


def find(points, label, y_range=None):
    return next(((x, y) for name, x, y in points if name.casefold().strip("|[]") == label.casefold()
                 and (y_range is None or y_range[0] <= y <= y_range[1])), None)


def scroll_right(center):
    # GNOME's own compositor input path works independently of XTEST wheel
    # translation. The session and its D-Bus are private to the hosted replay.
    from gi.repository import Gio, GLib

    xdotool("mousemove", *map(str, center))
    time.sleep(0.25)
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    service = "org.gnome.Mutter.RemoteDesktop"
    root = "/org/gnome/Mutter/RemoteDesktop"
    session, = bus.call_sync(service, root, service, "CreateSession", None, None,
                             Gio.DBusCallFlags.NONE, 3000, None).unpack()

    def call(method, args=None):
        return bus.call_sync(service, session, f"{service}.Session", method, args, None,
                             Gio.DBusCallFlags.NONE, 3000, None)

    call("Start")
    try:
        for _ in range(10):
            call("NotifyPointerAxis", GLib.Variant("(ddu)", (55.0, 0.0, 0)))
            time.sleep(0.04)
        call("NotifyPointerAxis", GLib.Variant("(ddu)", (0.0, 0.0, 1)))
        time.sleep(0.25)
    finally:
        call("Stop")


def native_scrollbar_drag(output, photos, breadcrumb, report):
    # The compact fixture's scrollbar is 24 logical points above the path label.
    x, y = photos[0], breadcrumb[1] - 24 * DISPLAY_SCALE
    end = x + 190 * DISPLAY_SCALE
    report["scrollbar_drag"] = {"start": [x, y], "end": [end, y]}
    xdotool("mousemove", str(x), str(y), "sleep", "0.35")
    capture(output, "04-scrollbar-hover")
    xdotool("mousedown", "1", "sleep", "0.16", "mousemove", str(x + 45 * DISPLAY_SCALE), str(y), "sleep", "0.08",
            "mousemove", str(end), str(y), "sleep", "0.16", "mouseup", "1")


def run_scene(app, fixture, output, appearance, size, report):
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": size[0], "height": size[1]},
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "HOME": str(home),
           "WAYLAND_DEBUG": "client", "OMP_THREAD_LIMIT": "1"}
    del env["DISPLAY"]
    trace = output / "wayland-client.log"
    title = fixture.name if fixture else "ArcForge"
    args = [app, fixture] if fixture else [app]
    with trace.open("wb") as log:
        app_process = subprocess.Popen(args, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            report["window"] = wait(f"keyboard focus in {title}", lambda: next((state
                for name, state in window_state(trace).items() if title in name and state["keyboard_focus"]), None))

            def read(*labels):
                assert app_process.poll() is None, "ArcForge exited during the capture"
                points = visible_labels(output, appearance, size)
                seen = " ".join(point[0] for point in points).casefold()
                report["last_visible_text"] = seen
                return points if all(label.casefold() in seen for label in labels) else None

            xdotool("mousemove", "5", "150")
            if fixture is None:
                wait("workspace and startup controls", lambda: read("previews and file details", "drop an archive", "new archive"))
                capture(output, "01-empty-workspace")
                return

            initial = wait("the archive outline", lambda: read("Workspace-demo.zip", "Photos", "Name", "Modified"))
            header = find(initial, "Name")
            photos = find(initial, "Photos")
            assert header and photos and header[1] < photos[1]
            # Data, Documents, and Photos start in that order. Right expands Photos.
            xdotool("key", "--clearmodifiers", "--delay", "250", "Down", "Down", "Down", "Right", "Down")
            image_labels = ("color-study.png", "7782 bytes", "crc32 verified", "filename and archive metadata")
            selected = wait("verified image and collapsed metadata", lambda: read(*image_labels))
            capture(output, "02-image-inspector")
            report["selected"] = "Photos/Color-study.png"

            def ratio():
                points = read(*image_labels)
                return points and find(points, "Ratio", (header[1] - 9 * DISPLAY_SCALE, header[1] + 9 * DISPLAY_SCALE))

            if size[0] == 1280 and ratio():
                report["ratio_at_rest"] = ratio()
                return
            offset = trace.stat().st_size
            try:
                scroll_right((photos[0], header[1] + 150 * DISPLAY_SCALE))
                report["ratio_after_horizontal_input"] = wait("Ratio after compositor axis input", ratio)
                report["horizontal_input"] = "Mutter RemoteDesktop session pointer axis"
            except Exception as error:
                report["axis_input_result"] = str(error)
                breadcrumb = next(((x, y) for name, x, y in reversed(selected)
                                   if name.casefold() == "color-study.png"
                                   and y > header[1] + 400 * DISPLAY_SCALE), None)
                assert breadcrumb, "The selected file's breadcrumb is not visible"
                native_scrollbar_drag(output, photos, breadcrumb, report)
                report["ratio_after_horizontal_input"] = wait("Ratio after scrollbar drag", ratio)
                report["horizontal_input"] = "XTEST drag of the ArcForge scrollbar"
            finally:
                events = trace.read_text(errors="replace")[offset:]
                report["scroll_protocol"] = re.findall(r"wl_pointer[@#]\d+\.(?:axis\w*|button|motion)\([^\n]*", events)[-30:]
            xdotool("mousemove", "5", "150")
            capture(output, "03-trailing-column")
        finally:
            wire = trace.read_text(errors="replace")
            report["compositor_sizes"] = re.findall(r"xdg_toplevel[@#]\d+\.configure\((\d+), (\d+),", wire)
            report["buffer_scales"] = re.findall(r"wl_surface[@#]\d+\.set_buffer_scale\((\d+)\)", wire)
            report["preferred_scales"] = re.findall(r"wp_fractional_scale_v1[@#]\d+\.preferred_scale\((\d+)\)", wire)
            if app_process.poll() is None:
                app_process.terminate()
                app_process.wait(timeout=8)


def current_output():
    from gi.repository import Gio

    service = "org.gnome.Mutter.DisplayConfig"
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    _, monitors, logical, _ = bus.call_sync(
        service, "/org/gnome/Mutter/DisplayConfig", service, "GetCurrentState",
        None, None, Gio.DBusCallFlags.NONE, 4000, None,
    ).unpack()
    assert len(monitors) == len(logical) == 1, "The isolated GNOME seat needs one monitor"
    scale = logical[0][2]
    current = next(mode for mode in monitors[0][1] if mode[-1].get("is-current"))
    return {"scale": scale, "pixels": list(current[1:3])}


def main():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, fixture, output = map(Path, sys.argv[1:4])
    source, appearance = sys.argv[4:]
    output.mkdir()
    original = fixture.read_bytes()
    report = {"source_commit": source, "architecture": platform.machine(), "appearance": appearance,
              "display": current_output(), "scenes": {}}
    try:
        assert report["display"] == {"scale": DISPLAY_SCALE, "pixels": [2880, 1800]}, report["display"]
        for layout, size in (("normal", (1280, 800)), ("compact", (900, 660))):
            for name, archive in (("empty", None), ("archive", fixture)):
                scene = report["scenes"][f"{layout}-{name}"] = {"status": "failed", "requested_client_size": size}
                run_scene(app, archive, output / layout / name, appearance, size, scene)
                assert str(DISPLAY_SCALE) in scene["buffer_scales"] or str(120 * DISPLAY_SCALE) in scene["preferred_scales"], scene
                scene["status"] = "passed"
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"], "The original fixture changed"


if __name__ == "__main__":
    main()
