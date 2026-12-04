"""Exercise empty-workspace pane toggles in an isolated nested Plasma session."""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import time

from PIL import Image
from Xlib import X, display
from Xlib.ext import xtest


CLIENT_WIDTH = 1100
CLIENT_HEIGHT = 680
PANE_WIDTHS = (220, 330)
PANE_NAMES = ("Files", "Inspector")
DIVIDER = b"\xbe\xbe\xbe"


def toolbar(image):
    # OCR identifies positions in the real composed window. A Files heading
    # in the sidebar can only come after its button at the top of the window.
    png = io.BytesIO()
    image.save(png, "PNG")
    result = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"],
        input=png.getvalue(), stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        check=True, timeout=6,
    )
    words = {}
    buttons = {}
    for row in result.stdout.decode().splitlines():
        fields = row.split("\t")
        if len(fields) != 12 or fields[0] != "5" or not fields[-1].strip():
            continue
        word = fields[-1].casefold()
        x, y, w, h = map(int, fields[6:10])
        words.setdefault(tuple(fields[1:5]), []).append(word)
        if word in {"files", "inspector"}:
            point = (x + w // 2, y + h // 2)
            if word not in buttons or point[1] < buttons[word][1]:
                buttons[word] = point
    labels = [" ".join(line) for line in words.values()]
    if not all(any(label.startswith(action) for label in labels) for action in ("open archive", "new archive")):
        return None
    if set(buttons) == {"files", "inspector"}:
        points = tuple(buttons[name.lower()] for name in PANE_NAMES)
        if abs(points[0][1] - points[1][1]) <= 4:
            return points
    return None


def set_factor(factor, environment):
    config = ["--file", "kdeglobals", "--group", "KDE", "--key", "AnimationDurationFactor"]
    subprocess.run(["kwriteconfig6", *config, "--notify", str(factor)], check=True, timeout=5, env=environment)
    value = subprocess.check_output(["kreadconfig6", *config], text=True, timeout=5, env=environment).strip()
    assert value == str(factor), f"KConfig read {value}, wanted {factor}"


def surface_edges(image, y, center):
    row = image.crop((0, y, image.width, y + 1)).tobytes()
    bright = [min(row[x:x + 3]) >= 225 for x in range(0, len(row), 3)]
    left = center
    right = center + 1
    while left > 2 and any(bright[left - 3:left]):
        left -= 1
    while right < image.width - 2 and any(bright[right:right + 3]):
        right += 1
    assert abs(right - left - CLIENT_WIDTH) <= 8, (left, right, y)
    return left, right


def pane_widths(strip, width, channels):
    stride = channels * width

    def divider(x):
        start = channels * x
        return all(strip[start + y * stride:start + y * stride + 3] == DIVIDER for y in (0, 5, 10))

    files = next((x for x in range(8, 350) if divider(x)), 0)
    inspector = next((x for x in range(width - 480, width - 8) if divider(x)), width)
    return files, width - inspector


def replay(application, output, source, initial_factor):
    if os.environ.get("XDG_CURRENT_DESKTOP") != "KDE" or not os.environ.get("WAYLAND_DISPLAY"):
        raise RuntimeError("Run in a nested Plasma Wayland session with an outer X11 display.")
    output.mkdir()
    settings = output / "portable"
    settings.mkdir()
    config = output / "kde-config"
    config.mkdir()
    home = output / "home"
    for label in ("Desktop", "Documents", "Downloads"):
        (home / label).mkdir(parents=True)
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": CLIENT_WIDTH, "height": CLIENT_HEIGHT},
        "pane_sizes": {"favorites": PANE_WIDTHS[0], "inspector": PANE_WIDTHS[1]},
    }) + "\n")
    environment = dict(os.environ, HOME=str(home), XDG_CONFIG_HOME=str(config),
                       ARCFORGE_PORTABLE_HOME=str(settings), WAYLAND_DEBUG="client")
    environment.pop("DISPLAY")
    desktop = display.Display()
    root = desktop.screen().root
    geometry = root.get_geometry()
    size = geometry.width, geometry.height
    # Keep the pointer inside the host compositor but clear of the toolbar
    # and its hover hints across repeated starts on the same display.
    xtest.fake_input(desktop, X.MotionNotify, x=size[0] // 2, y=size[1] // 2)
    desktop.sync()
    with application.open("rb") as executable:
        application_hash = hashlib.file_digest(executable, "sha256").hexdigest()
    report = {"status": "failed", "source": source, "binary_sha256": application_hash,
              "outer_pixels": size, "initial_factor": initial_factor, "transitions": []}

    def frame():
        data = root.get_image(0, 0, *size, X.ZPixmap, 0xFFFFFFFF).data
        return Image.frombytes("RGB", size, data, "raw", "BGRX")

    def widths(image=None):
        if image is None:
            data = root.get_image(left, sample_y, right - left, 11, X.ZPixmap, 0xFFFFFFFF).data
            return pane_widths(data, right - left, 4)
        strip = image.crop((left, sample_y, right, sample_y + 11)).tobytes()
        return pane_widths(strip, right - left, 3)

    def sample_transition(index, point, factor, phase, opening):
        current, expected = (0, initial[index]) if opening else (initial[index], 0)
        assert widths()[index] == current
        xtest.fake_input(desktop, X.MotionNotify, x=point[0], y=point[1])
        desktop.sync()
        pointer = root.query_pointer()
        assert (pointer.root_x, pointer.root_y) == point
        # Give the nested compositor time to deliver the pointer motion and
        # press separately from the release that starts the transition.
        time.sleep(0.08)
        xtest.fake_input(desktop, X.ButtonPress, 1)
        desktop.sync()
        time.sleep(0.05)
        xtest.fake_input(desktop, X.ButtonRelease, 1)
        start = time.monotonic()
        desktop.flush()
        samples = [[0.0, current]]
        middle = None
        while time.monotonic() - start < 0.6:
            measured = widths()
            assert measured[1 - index] == initial[1 - index], measured
            width = measured[index]
            if width != samples[-1][1]:
                samples.append([round((time.monotonic() - start) * 1000, 1), width])
            if middle is None and 0.20 * initial[index] < width < 0.80 * initial[index]:
                candidate = frame()
                captured_widths = widths(candidate)
                if 0.20 * initial[index] < captured_widths[index] < 0.80 * initial[index]:
                    assert captured_widths[1 - index] == initial[1 - index]
                    middle = candidate
            time.sleep(0.004)
        settled = widths()
        label = f"{phase}-{PANE_NAMES[index].lower()}-{'open' if opening else 'close'}"
        report["transitions"].append({
            "transition": label, "factor": factor, "initial_px": current,
            "settled_px": settled[index], "other_pane_px": settled[1 - index], "samples_ms_px": samples,
        })
        print(label, settled, len(samples), flush=True)
        assert settled[index] == samples[-1][1] == expected, (label, samples, expected)
        assert settled[1 - index] == initial[1 - index], (label, settled)
        assert (len(samples) > 2) == bool(factor), (label, samples)
        assert (middle is not None) == bool(factor), (label, samples)
        if not factor:
            assert samples[-1][0] <= 250, (label, samples)
        direction = 1 if opening else -1
        assert all(direction * (b[1] - a[1]) > 0 for a, b in zip(samples, samples[1:])), samples
        if not opening and phase == "startup-enabled":
            middle.save(output / f"{label}.png")
        if not opening and phase == "startup-disabled":
            after = frame()
            assert widths(after) == settled
            after.save(output / f"{label}.png")

    set_factor(initial_factor, environment)
    trace = output / "wayland-client.log"
    with trace.open("wb") as log:
        app = subprocess.Popen([application], env=environment, stdout=log, stderr=log)
        report["pid"] = app.pid
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline and app.poll() is None:
                image = frame()
                buttons = toolbar(image)
                if buttons:
                    break
                time.sleep(0.12)
            else:
                frame().save(output / "startup-unexpected.png")
                raise RuntimeError("The light startup toolbar and empty archive prompt did not appear.")
            sample_y = buttons[0][1] + 390
            center = (buttons[0][0] + buttons[1][0]) // 2
            left, right = surface_edges(image, sample_y, center)
            initial = widths()
            assert all(abs(a - b) <= 3 for a, b in zip(initial, PANE_WIDTHS)), initial
            report.update(toolbar=buttons, initial_px=initial, sample_y=sample_y, surface_edges=[left, right])
            image.save(output / "startup.png")
            phases = (("startup-enabled", 1), ("live-disabled", 0), ("live-enabled", 1))
            if initial_factor == 0:
                phases = (("startup-disabled", 0),)
            for phase, factor in phases:
                if phase.startswith("live-"):
                    set_factor(factor, environment)
                    time.sleep(0.5)
                for index, point in enumerate(buttons):
                    for opening in (False, True):
                        sample_transition(index, point, factor, phase, opening)
            events = trace.read_text(errors="replace")
            report["wayland_toplevel"] = "get_toplevel(new id xdg_toplevel" in events
            report["wayland_primary_button_events"] = sum(
                "wl_pointer" in line and ".button(" in line and ", 272, " in line
                for line in events.splitlines()
            )
            assert app.poll() is None and report["wayland_toplevel"], "application left the Wayland session"
            assert report["wayland_primary_button_events"] >= 2 * len(report["transitions"])
            report["status"] = "passed"
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=6)
            desktop.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--initial-factor", type=int, choices=(0, 1), default=1)
    values = parser.parse_args()
    replay(values.application.resolve(), values.output.resolve(), values.source, values.initial_factor)
