"""Verify oversized baseline and progressive JPEG pixels in the Inspector."""

import io
import json
import os
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile, ZipInfo

from PIL import Image, ImageDraw
import pyatspi

from check_wayland_archive_go import click
from check_wayland_window_captions import capture, wait, window_state
from probe_plasma_extraction_report import matching
from window_origin import origin


def fixture(archive_path):
    cases = {"Baseline.jpg": ((194, 27, 159), False),
             "Progressive.jpg": ((30, 160, 66), True)}
    entries = {}
    with ZipFile(archive_path, "x") as archive:
        for name, (color, progressive) in cases.items():
            picture = Image.new("RGB", (8000, 6000), color)
            draw = ImageDraw.Draw(picture)
            draw.rectangle((0, 0, 7999, 1700), fill=(20, 66, 130))
            draw.ellipse((2500, 1400, 5500, 4300), fill=(239, 191, 61))
            buffer = io.BytesIO()
            picture.save(buffer, "JPEG", quality=86, subsampling=2, progressive=progressive)
            payload = buffer.getvalue()
            assert len(payload) < 4 * 1024 * 1024
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), payload)
            entries[name] = (color, len(payload))
    return entries


def colorful_pixels(frame_path, region, expected):
    with Image.open(frame_path) as frame:
        pixels = frame.convert("RGB").crop(region).getdata()
        return sum(all(abs(actual - target) <= 12 for actual, target in zip(rgb, expected))
                   for rgb in pixels)


def run(app, output, source):
    output.mkdir()
    portable = output / "settings"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 200, "inspector": 300},
    }))
    archive = output / "Large photos.zip"
    cases = fixture(archive)
    before = archive.read_bytes()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source": source, "status": "failed", "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "scenes": {}}
    with trace.open("wb") as log:
        process = subprocess.Popen([app, archive], env=env, stdout=log, stderr=log)
        try:
            def window():
                return next((state for title, state in window_state(trace).items()
                             if archive.name in title and state["keyboard_focus"]), None)

            state = wait("focused native ArcForge window", window)
            assert state["decoration_mode"] == 2, state
            assert state["window_geometry"] == [900, 660], state
            x, y = origin(trace, state["surface"])
            report.update(window=state, origin=[x, y])
            region = (x + 605, y + 100, x + 895, y + 380)
            observed = output / "last.png"

            for index, (entry, (color, size)) in enumerate(cases.items(), 1):
                report["stage"] = entry
                row = wait("visible " + entry, lambda: matching(
                    desktop, process.pid, (entry,), pyatspi.STATE_SHOWING))
                rect = row.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
                click((x + rect.x + 32, y + rect.y + rect.height // 2))

                def ready():
                    if not matching(desktop, process.pid, (entry,), pyatspi.STATE_SELECTED):
                        return None
                    if not matching(desktop, process.pid, (f"Previewed {size} bytes · CRC32 verified",)):
                        return None
                    subprocess.run(["import", "-window", "root", str(observed)],
                                   check=True, timeout=6)
                    count = colorful_pixels(observed, region, color)
                    return count if count > 1000 else None

                wait("verified, decoded preview pixels for " + entry, ready)
                scene = f"{index:02}-{entry.removesuffix('.jpg').lower()}"
                capture(output, scene)
                count = colorful_pixels(output / (scene + ".png"), region, color)
                assert count > 1000 and window() == state, (entry, count)
                report["scenes"][scene] = {"entry": entry, "original_bytes": size,
                                            "original_dimensions": [8000, 6000],
                                            "matching_pixels": count}
            assert archive.read_bytes() == before
            report.update(status="passed", archive_unchanged=True)
        except Exception as error:
            report["error"] = repr(error)
            subprocess.run(["import", "-window", "root", str(output / "failure.png")],
                           timeout=6, check=False)
            raise
        finally:
            process.terminate()
            process.wait(timeout=10)
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]).resolve(), sys.argv[3])
