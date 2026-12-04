"""Replay native title-bar dragging, maximization, and restoration on Wayland."""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
from zipfile import ZipFile, ZipInfo

from check_wayland_window_captions import capture, wait, window_state


def caption(frame):
    width, height = (1600, 1000)
    pixels = subprocess.check_output(
        ["convert", str(frame), "-depth", "8", "rgb:-"], timeout=8
    )
    assert len(pixels) == width * height * 3

    def light_pixels(y):
        row = pixels[y * width * 3:(y + 1) * width * 3]
        return [x for x, rgb in enumerate(zip(row[::3], row[1::3], row[2::3]))
                if min(rgb) > 185]

    # The disposable desktop background is dark. A long light row must
    # belong to the single, light ArcForge window in this session.
    top = next(y for y in range(350) if len(light_pixels(y)) > 500)
    row = light_pixels(top + 16)
    return min(row), top, max(row) - min(row) + 1, 34


def screenshot(output, name):
    capture(output, name)
    return caption(output / f"{name}.png")


def pointer(*args):
    subprocess.run(["xdotool", *(str(arg) for arg in args)], check=True, timeout=5)


def requests(trace, offset, pattern):
    with trace.open("r", errors="replace") as events:
        events.seek(offset)
        return re.findall(pattern, events.read())


def size(trace, offset, minimum, upper):
    for w, h in requests(trace, offset, r"xdg_toplevel[@#]\d+\.configure\((\d+), (\d+), array"):
        width, height = int(w), int(h)
        if minimum <= width <= upper and height:
            return [width, height]
    return None


def run(application, output, source, compositor):
    output.mkdir()
    preferences = output / "portable"
    preferences.mkdir()
    (preferences / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 1040, "height": 700},
    }) + "\n")

    archive_name = "caption-demo.zip"
    archive_path = output / archive_name
    with ZipFile(archive_path, "w") as archive:
        archive.writestr(ZipInfo("Guide.txt", (2026, 1, 15, 10, 30, 0)), "ArcForge caption replay\n")

    trace = output / "wayland-client.log"
    demo_home = output / "home"
    for label in ("Archives", "Projects"):
        (demo_home / label).mkdir(parents=True)
    env = {
        **os.environ,
        "ARCFORGE_PORTABLE_HOME": str(preferences),
        "WAYLAND_DEBUG": "client",
        "HOME": str(demo_home),
    }
    env.pop("DISPLAY", None)
    report = {"source": source, "compositor": compositor, "status": "failed"}

    def window():
        return next(
            (state for title, state in window_state(trace).items()
             if archive_name in title and state["keyboard_focus"]), None
        )

    with trace.open("xb") as log:
        app = subprocess.Popen([application, str(archive_path)], env=env, stdout=log, stderr=log)
        try:
            initial = wait("opening the named archive", window)
            report["window"] = initial
            if compositor == "plasma":
                assert initial["decoration_mode"] == 2, initial
            before = screenshot(output, "01-before-drag")
            x, y = before[0] + before[2] // 2 + 120, before[1] + before[3] // 2
            offset = trace.stat().st_size
            pointer("mousemove", x, y, "sleep", 0.1, "mousedown", 1, "sleep", 0.15)
            for step in range(1, 9):
                pointer("mousemove", x + step * 10, y + step * 8, "sleep", 0.025)
            pointer("mouseup", 1)
            if initial["decoration_mode"] != 2:
                wait("client title-bar move request", lambda: requests(
                    trace, offset, r"xdg_toplevel[@#]\d+\.move\("
                ))
            after = screenshot(output, "02-after-drag")
            motion = (after[0] - before[0], after[1] - before[1])
            assert all(abs(a - b) <= 16 for a, b in zip(motion, (80, 64))), motion
            report["drag"] = {"pointer_delta": [80, 64], "visible_caption_delta": motion}

            def double_click(where):
                pointer("mousemove", where[0] + where[2] // 2 + 120, where[1] + where[3] // 2,
                        "sleep", 0.15, "click", "--repeat", 2, "--delay", 115, 1)

            offset = trace.stat().st_size
            double_click(after)
            report["maximized_size"] = wait("maximized workspace configure", lambda: size(trace, offset, 1350, 1700))
            maximized = screenshot(output, "03-maximized")
            assert maximized[1] < after[1], (maximized, after)
            offset = trace.stat().st_size
            double_click(maximized)
            report["restored_size"] = wait("restored workspace configure", lambda: size(trace, offset, 990, 1095))
            restored = screenshot(output, "04-restored")
            assert abs(restored[0] - after[0]) <= 8 and abs(restored[1] - after[1]) <= 8, (restored, after)
            assert window()["surface"] == initial["surface"]
            if compositor == "plasma":
                # The nested KWin launcher may disable global shortcuts.
                offset = trace.stat().st_size
                pointer("mousemove", restored[0] + restored[2] - 16, restored[1] + 16, "click", 1)
                assert app.wait(timeout=5) == 0
                assert requests(trace, offset, r"xdg_toplevel[@#]\d+\.close\(\)")
                report["closed_with_caption"] = True
            else:
                pointer("key", "alt+F4")
                assert app.wait(timeout=5) == 0
            report["status"] = "passed"
        except Exception as error:
            report["reason"] = str(error)
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument(
        "--compositor", choices=("standalone-mutter", "gnome-shell", "plasma"),
        default="standalone-mutter",
    )
    args = parser.parse_args()
    run(args.application.resolve(), args.output.resolve(), args.source, args.compositor)
