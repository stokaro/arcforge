"""Capture the compact ArcForge workspace on the disposable GNOME Wayland seat."""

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


def visible_labels(output, appearance):
    original = output / "last-frame.png"
    subprocess.run(["import", "-window", "root", str(original)], check=True, timeout=6)
    # Limit OCR to the centered client. Keep the published desktop frames untouched.
    adjust = ["-negate"] if appearance == "dark" else []
    region = subprocess.check_output([
        "convert", str(original), "-crop", "960x755+240+65", "+repage", "-colorspace", "gray",
        *adjust, "-resize", "200%", "png:-",
    ], timeout=6)
    rows = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=region,
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True, timeout=8,
    ).stdout.decode()
    return [(
        row["text"],
        240 + (int(row["left"]) + int(row["width"]) // 2) // 2,
        65 + (int(row["top"]) + int(row["height"]) // 2) // 2,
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
    x, bottom = photos[0], breadcrumb[1]
    left, top = x - 50, bottom - 46
    width, height = 100, 42

    def pixels(frame):
        return subprocess.check_output([
            "convert", str(output / f"{frame}.png"), "-crop", f"{width}x{height}+{left}+{top}",
            "+repage", "-depth", "8", "gray:-",
        ], timeout=6)

    original = pixels("02-image-inspector")
    hover = []
    for advance in (8, 18, 30):
        xdotool("mousemove", str(x), str(bottom - advance), "sleep", "0.35")
        name = f"scrollbar-hover-{advance}"
        capture(output, name)
        hovered = pixels(name)
        for line in range(height):
            start = line * width
            score = sum(abs(a - b) >= 10 for a, b in zip(original[start:start + width], hovered[start:start + width]))
            hover.append((score, top + line, advance))
    report["scrollbar_hover"] = sorted(hover, reverse=True)[:12]
    score, y, _ = max(hover)
    assert score >= 40, "No horizontal scrollbar thumb became visible on hover"
    xdotool("mousemove", str(x), str(y), "sleep", "0.25",
            "mousedown", "1", "sleep", "0.16", "mousemove", str(x + 190), str(y),
            "sleep", "0.16", "mouseup", "1")


def run_scene(app, fixture, output, appearance, report):
    portable = output / "portable"
    portable.mkdir(parents=True)
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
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
                points = visible_labels(output, appearance)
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
                return points and find(points, "Ratio", (header[1] - 9, header[1] + 9))

            offset = trace.stat().st_size
            try:
                scroll_right((photos[0], header[1] + 150))
                report["ratio_after_horizontal_input"] = wait("Ratio after compositor axis input", ratio)
                report["horizontal_input"] = "Mutter RemoteDesktop session pointer axis"
            except Exception as error:
                report["axis_input_result"] = str(error)
                breadcrumb = find(selected, "Color-study.png", (header[1] + 400, header[1] + 520))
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
            with trace.open("r", errors="replace") as stream:
                report["compositor_sizes"] = re.findall(r"xdg_toplevel[@#]\d+\.configure\((\d+), (\d+),", stream.read())
            if app_process.poll() is None:
                app_process.terminate()
                app_process.wait(timeout=8)


def main():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    app, fixture, output = map(Path, sys.argv[1:4])
    source, appearance = sys.argv[4:]
    output.mkdir()
    original = fixture.read_bytes()
    report = {"source_commit": source, "architecture": platform.machine(), "appearance": appearance,
              "requested_client_size": [900, 660], "scenes": {}}
    try:
        for name, archive in (("empty", None), ("archive", fixture)):
            scene = report["scenes"][name] = {"status": "failed"}
            run_scene(app, archive, output / name, appearance, scene)
            scene["status"] = "passed"
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"], "The original fixture changed"


if __name__ == "__main__":
    main()
