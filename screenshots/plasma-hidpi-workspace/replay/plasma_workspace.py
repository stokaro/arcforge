"""Replay normal and compact ArcForge windows on a scaled KDE Plasma Wayland seat."""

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


def visible_labels(output, appearance):
    left, top = 0, 0
    original = output / "last-frame.png"
    subprocess.run(["import", "-window", "root", str(original)], check=True, timeout=6)
    adjust = ["-negate"] if appearance == "dark" else []
    region = subprocess.check_output([
        "convert", str(original), "-colorspace", "gray",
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

            assert report["window"]["decoration_mode"] == 2, report["window"]

            def read(*labels):
                assert app_process.poll() is None, "ArcForge exited during the capture"
                points = visible_labels(output, appearance)
                seen = " ".join(point[0] for point in points).casefold()
                seen = re.sub(r"(?<=\d),(?=\d)", "", seen)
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
            image_labels = ("color-study.png", "png image", "verified", "filename and archive metadata")
            selected = wait("verified image and collapsed metadata", lambda: read(*image_labels))
            capture(output, "02-image-inspector")
            report["selected"] = "Photos/Color-study.png"

            def ratio_in(points):
                return find(points, "Ratio", (header[1] - 9 * DISPLAY_SCALE, header[1] + 9 * DISPLAY_SCALE))

            if size[0] == 1280:
                report["ratio_at_rest"] = ratio_in(selected) or ratio_in(initial)
                assert report["ratio_at_rest"], "Ratio did not appear in the normal-width header"
                return

            def ratio():
                points = read("color-study.png", "1 selected", "verified")
                return points and ratio_in(points)
            offset = trace.stat().st_size
            try:
                breadcrumb = next(((x, y) for name, x, y in reversed(selected)
                                   if name.casefold() == "color-study.png"
                                   and y > header[1] + 400 * DISPLAY_SCALE), None)
                assert breadcrumb, "The selected file's breadcrumb is not visible"
                native_scrollbar_drag(output, photos, breadcrumb, report)
                xdotool("mousemove", "5", "150")
                report["ratio_after_horizontal_input"] = wait("Ratio after scrollbar drag", ratio)
                report["horizontal_input"] = "XTEST drag of the ArcForge scrollbar"
            finally:
                events = trace.read_text(errors="replace")[offset:]
                report["scroll_protocol"] = re.findall(r"wl_pointer[@#]\d+\.(?:axis\w*|button|motion)\([^\n]*", events)[-30:]
            capture(output, "03-trailing-column")
        finally:
            wire = trace.read_text(errors="replace")
            report["compositor_sizes"] = re.findall(r"xdg_toplevel[@#]\d+\.configure\((\d+), (\d+),", wire)
            report["buffer_scales"] = re.findall(r"wl_surface[@#]\d+\.set_buffer_scale\((\d+)\)", wire)
            report["preferred_scales"] = re.findall(r"wp_fractional_scale_v1[@#]\d+\.preferred_scale\((\d+)\)", wire)
            report["viewport_destinations"] = re.findall(r"wp_viewport[@#]\d+\.set_destination\((\d+), (\d+)\)", wire)
            report["shared_memory_sizes"] = re.findall(r"wl_shm_pool[@#]\d+\.create_buffer\([^,]+, \d+, (\d+), (\d+),", wire)
            report["egl_dma_buffer_sizes"] = re.findall(r"zwp_linux_buffer_params_v1[@#]\d+\.create_immed\([^,]+, (\d+), (\d+),", wire)
            if app_process.poll() is None:
                app_process.terminate()
                app_process.wait(timeout=8)


def current_output():
    query = subprocess.check_output(["kscreen-doctor", "--outputs"], text=True, timeout=6)
    output = re.sub(r"\x1b\[[0-9;]*m", "", query)
    scale = re.search(r"^\s*Scale:\s*([0-9.]+)", output, re.MULTILINE)
    mode = re.search(r"\b(\d+)x(\d+)@[\d.]+\*", output)
    assert scale and mode, output
    assert len(re.findall(r"^Output:", output, re.MULTILINE)) == 1, output
    return {"scale": float(scale[1]), "pixels": [int(mode[1]), int(mode[2])]}


def main():
    assert os.environ.get("XDG_CURRENT_DESKTOP") == "KDE"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-plasma"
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
                try:
                    run_scene(app, archive, output / layout / name, appearance, size, scene)
                    assert str(120 * DISPLAY_SCALE) in scene["preferred_scales"], scene
                    logical_size = tuple(map(str, size))
                    pixel_size = tuple(str(value * DISPLAY_SCALE) for value in size)
                    assert logical_size in scene["viewport_destinations"], scene
                    assert pixel_size in scene["shared_memory_sizes"] or pixel_size in scene["egl_dma_buffer_sizes"], scene
                    scene["status"] = "passed"
                except Exception as error:
                    scene["error"] = str(error)
                    print(f"{layout}-{name}: {error}", file=sys.stderr, flush=True)
    finally:
        report["archive_unchanged"] = original == fixture.read_bytes()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    assert report["archive_unchanged"], "The original fixture changed"
    assert all(scene["status"] == "passed" for scene in report["scenes"].values()), "One or more Plasma scenes failed"


if __name__ == "__main__":
    main()
