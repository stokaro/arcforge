"""Replay detached image navigation and presentation on a real X11 desktop."""

import json
import os
from pathlib import Path
import subprocess
import sys

import pyatspi

from check_wayland_archive_go import editor_values, find, keys, snapshot, wait, walk
from check_wayland_detached_preview import activate
from check_x11_archive_open_scroll import xdotool
from check_x11_document_windows import visible_windows
from generate_image_browser_fixture import generate


RED = "01 Gallery Red.png"
GREEN = "04 Gallery Green.png"
BROKEN = "05 Gallery Broken.png"


def pixels(path):
    return subprocess.check_output(
        ["convert", str(path), "-resize", "96x96!", "-depth", "8", "rgb:-"],
        timeout=8,
    )


def coverage(rgb, green=False):
    samples = list(zip(rgb[0::3], rgb[1::3], rgb[2::3]))
    return sum(
        (g > 122 and r < 64 and b < 71) if green else (r > 170 and g < 64 and b < 64)
        for r, g, b in samples
    ) / len(samples)

def white_tile(rgb):
    points = []
    for y in range(25, 76):
        for x in range(20, 45):
            i = (y * 96 + x) * 3
            if min(rgb[i:i + 3]) >= 238:
                points.append((x, y))
    if not points or len(points) > 250:
        return None
    return tuple(sum(point[axis] for point in points) / len(points) for axis in (0, 1))


def run(application, output, source):
    assert os.environ["ARCFORGE_REPLAY_SESSION"] == "x11"
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": "light", "favorites_visible": False, "inspector_visible": False,
    }) + "\n")
    archive = output / "Image Browser.zip"
    generate(archive)
    original = archive.read_bytes()
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"source_commit": source, "desktop": "Openbox", "session": "x11", "status": "failed"}

    def window(title):
        return next((frame for app in desktop if app.name == "arcforge" for frame in app if frame.name == title), None)

    def control(title, label, role=None):
        return (root := window(title)) and find(root, label, role)

    def row(title, name):
        return (root := window(title)) and next((
            item for item in walk(root) if item.getRoleName() == "table row"
            and (item.name == name or item.name.startswith(name + ", "))
        ), None)

    def click(item):
        box = item.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
        assert box.width > 0 and box.height > 0, "Control has no visible native bounds"
        xdotool("mousemove", str(box.x + box.width // 2), str(box.y + box.height // 2), "click", "1")

    def capture(name):
        path = output / f"{name}.png"
        snapshot(path)
        return pixels(path)

    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable)}
    with (output / "application.log").open("xb") as log:
        with subprocess.Popen([application, "--", archive], env=env, stdout=log, stderr=log) as process:
            workspace = f"{archive.name} — ArcForge"

            def preview(entry, fullscreen):
                title = f"{entry} — Preview"
                for ident, name in visible_windows(process.pid).items():
                    if name != title or xdotool("getactivewindow") != ident:
                        continue
                    flags = subprocess.check_output(
                        ["xprop", "-id", ident, "-notype", "_NET_WM_STATE"], text=True, timeout=5
                    )
                    if ("_NET_WM_STATE_FULLSCREEN" in flags) == fullscreen:
                        return ident
                return None

            def fitted_pixels(name, green=False, reference=None):
                data = capture(name)
                area = coverage(data, green)
                if (reference is None and area > 0.4) or (reference is not None and abs(area - reference) < 0.06):
                    return data
                return None

            try:
                def opened():
                    if process.poll() is not None:
                        raise AssertionError(f"ArcForge exited during archive startup: {process.returncode}")
                    return row(workspace, "02 Hidden Blue.png")

                wait("the archive's hidden candidate before filtering", opened)
                keys("ctrl+f")
                wait("keyboard focus in the archive search", lambda: (root := window(workspace))
                     and list(editor_values(root, focused_only=True)))
                xdotool("type", "--clearmodifiers", "Gallery")
                start = wait("filtered rows in the archive", lambda: (
                    row(workspace, RED) if row(workspace, "02 Hidden Blue.png") is None
                    and row(workspace, "03 Gallery Notes.txt") else None
                ))
                click(start)
                wait("the red row to be selected", lambda: (selected := row(workspace, RED))
                     and selected.getState().contains(pyatspi.STATE_SELECTED))
                keys("space")
                title = f"{RED} — Preview"
                ident = wait("the detached native preview", lambda: preview(RED, False))
                activate(wait("Full Screen preview control", lambda: control(title, "Full Screen", "push button")))
                assert wait("a full-screen preview with the same window ID", lambda: preview(RED, True)) == ident
                initial = wait("the fitted red pixels", lambda: fitted_pixels("01-fullscreen-fit"))
                fitted = coverage(initial)
                activate(wait("Zoom In", lambda: control(title, "Zoom In", "push button")))

                def zoomed_image():
                    data = capture("02-fullscreen-zoom")
                    return data if coverage(data) > fitted + 0.12 else None

                zoomed = wait("real enlargement of the red image", zoomed_image)
                marker = white_tile(zoomed)
                assert marker, "The fixture's white tile was not visible after zooming"
                canvas = wait("the zoomed canvas", lambda: control(title, "Archive image"))
                box = canvas.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
                x, y = box.x + box.width // 2, box.y + box.height // 2
                xdotool("mousemove", str(x), str(y), "mousedown", "1", "sleep", "0.12",
                        "mousemove", str(x), str(y + box.height // 8), "sleep", "0.15", "mouseup", "1")

                def panned_image():
                    data = capture("03-fullscreen-pan")
                    moved = white_tile(data)
                    return moved and moved[1] > marker[1] + 3 and abs(moved[0] - marker[0]) < 2.5

                wait("the marker to move while dragging the zoomed image", panned_image)
                activate(wait("Fit", lambda: control(title, "Fit", "push button")))
                wait("the original fitted area", lambda: fitted_pixels("04-fit-restored", reference=fitted))
                keys("Right")
                assert wait("the visible green image in the same fullscreen window", lambda: preview(GREEN, True)) == ident
                wait("fitted green pixels", lambda: fitted_pixels("05-next-visible-image", True, fitted))
                keys("Right")
                broken_title = f"{BROKEN} — Preview"
                wait("the image-named text bytes in the original fullscreen preview", lambda: (
                    preview(BROKEN, True) == ident
                    and control(broken_title, "This member has an image name and plain text bytes.")
                    and not control(broken_title, "Archive image")
                ))
                keys("Left")
                assert wait("the green preview after Left", lambda: preview(GREEN, True)) == ident
                keys("Escape")
                assert wait("the same preview leaving full screen", lambda: preview(GREEN, False)) == ident
                keys("Escape")
                wait("the archive's native window to regain focus and retain the image", lambda: (
                    visible_windows(process.pid).get(xdotool("getactivewindow")) == workspace
                    and (selected := row(workspace, GREEN))
                    and selected.getState().contains(pyatspi.STATE_SELECTED)
                    and ident not in visible_windows(process.pid)
                ))
                assert archive.read_bytes() == original
                report["status"] = "passed"
            except Exception as error:
                report["error"] = str(error)
                snapshot(output / "failure.png")
                raise
            finally:
                (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
                process.terminate()


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
