#!/usr/bin/env python3
"""Replay pane toggles, held dividers and marquee selection in a nested Wayland desktop.

The compositor runs inside an outer Xvfb display. XTEST input reaches the
compositor, which forwards it to ArcForge as Wayland pointer events. Every
measurement reads the composed outer frame, so it covers what the desktop
actually presented. Run it once per desktop motion setting.
"""

import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import time

from PIL import Image, ImageOps
from Xlib import X, display
from Xlib.ext import xtest


CLIENT = (1100, 640)
# Logical size of the nested compositor output set by the launcher.
OUTPUT = (1440, 900)
PANES = (220, 330)
NAMES = ("files", "inspector")
FIXTURE_ROWS = 320


class Desktop:
    def __init__(self, scale):
        self.scale = scale
        self.x = display.Display()
        self.root = self.x.screen().root
        geometry = self.root.get_geometry()
        self.size = geometry.width, geometry.height

    def frame(self, box=None):
        left, top, width, height = box or (0, 0, *self.size)
        data = self.root.get_image(left, top, width, height, X.ZPixmap, 0xFFFFFFFF).data
        return Image.frombytes("RGB", (width, height), data, "raw", "BGRX")

    def move(self, point):
        xtest.fake_input(self.x, X.MotionNotify, x=int(point[0]), y=int(point[1]))
        self.x.sync()
        pointer = self.root.query_pointer()
        assert (pointer.root_x, pointer.root_y) == (int(point[0]), int(point[1])), (pointer.root_x, pointer.root_y, point)

    def button(self, down):
        xtest.fake_input(self.x, X.ButtonPress if down else X.ButtonRelease, 1)
        self.x.sync()

    def click(self, point):
        self.move(point)
        time.sleep(0.08)
        self.button(True)
        time.sleep(0.05)
        self.button(False)

    def glide(self, start, end, steps=12, delay=0.012):
        for step in range(1, steps + 1):
            self.move((start[0] + (end[0] - start[0]) * step / steps,
                       start[1] + (end[1] - start[1]) * step / steps))
            time.sleep(delay)


def ocr(image, region=None, psm="11"):
    if region:
        image = image.crop(region)
    png = io.BytesIO()
    image.save(png, "PNG")
    result = subprocess.run(["tesseract", "stdin", "stdout", "--psm", psm, "tsv"], input=png.getvalue(),
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True, timeout=20,
                            env=dict(os.environ, OMP_THREAD_LIMIT="1"))
    words = []
    ox, oy = (region[0], region[1]) if region else (0, 0)
    for row in result.stdout.decode().splitlines():
        fields = row.split("\t")
        if len(fields) != 12 or fields[0] != "5" or not fields[-1].strip():
            continue
        x, y, w, h = map(int, fields[6:10])
        words.append({"text": fields[-1].strip(), "x": ox + x, "y": oy + y, "w": w, "h": h,
                      "line": tuple(fields[1:5])})
    return words


def center(word):
    return word["x"] + word["w"] // 2, word["y"] + word["h"] // 2


def toolbar(words):
    buttons = {}
    for word in words:
        name = word["text"].casefold().strip("|[]()")
        if name in NAMES:
            point = center(word)
            if name not in buttons or point[1] < buttons[name][1]:
                buttons[name] = point
    if set(buttons) == set(NAMES) and abs(buttons["files"][1] - buttons["inspector"][1]) <= 6:
        return buttons["files"], buttons["inspector"]
    return None


class Dividers:
    """Measure both pane dividers in a horizontal band of the composed frame."""

    def __init__(self, desktop, y, image, toolbar_points):
        self.desktop = desktop
        s = desktop.scale
        self.rows = (0, 5 * s, 10 * s)
        self.y = y
        width = image.width
        pixels = image.load()

        def uniform(x):
            colors = [pixels[x, y + r] for r in self.rows]
            return all(max(abs(a - b) for a, b in zip(colors[0], c)) <= 2 for c in colors[1:])

        def luminance(x, r):
            return sum(pixels[x, y + r]) / 3

        candidates = []
        for x in range(4 * s, width - 4 * s):
            if not uniform(x):
                continue
            here = [luminance(x, r) for r in self.rows]
            if all(abs(h - luminance(x - 3 * s, r)) > 8 and abs(h - luminance(x + 3 * s, r)) > 8
                   for h, r in zip(here, self.rows)):
                if not candidates or x - candidates[-1][-1] > 1:
                    candidates.append([x])
                else:
                    candidates[-1].append(x)
        lines = [run[0] for run in candidates]
        expected = (CLIENT[0] - PANES[0] - PANES[1]) * s
        lo, hi = toolbar_points[0][0], toolbar_points[1][0]
        pairs = [(a, b) for a in lines for b in lines
                 if lo < a < b < hi and abs(b - a - expected) <= 4 * s]
        assert pairs, f"No divider pair {expected}px apart between the toolbar toggles in {lines}"
        middle = (lo + hi) / 2
        self.files0, self.inspector0 = min(pairs, key=lambda pair: abs((pair[0] + pair[1]) / 2 - middle))
        self.files_color = pixels[self.files0, y]
        self.inspector_color = pixels[self.inspector0, y]
        self.left = self.files0 - PANES[0] * s
        self.right = self.inspector0 + PANES[1] * s
        self.lines = lines

    def calibration(self):
        return {"band_y": self.y, "files_line_x": self.files0, "inspector_line_x": self.inspector0,
                "files_color": self.files_color, "inspector_color": self.inspector_color,
                "client_left_x": self.left, "client_right_x": self.right}

    def widths(self, image=None):
        s = self.desktop.scale
        box = (self.left - 2 * s, self.y, self.right - self.left + 4 * s, 10 * s + 1)
        if image is None:
            strip = self.desktop.frame(box)
        else:
            strip = image.crop((box[0], box[1], box[0] + box[2], box[1] + box[3]))
        pixels = strip.load()
        offset = box[0]

        def matches(x, color):
            return all(max(abs(a - b) for a, b in zip(pixels[x - offset, r], color)) <= 3 for r in self.rows)

        files = next((x for x in range(self.left + s, self.left + CLIENT[0] * s // 2 + 1)
                      if matches(x, self.files_color)), None)
        inspector = next((x for x in range(self.right - 460 * s, self.right - s)
                          if matches(x, self.inspector_color)), None)
        files_width = 0.0 if files is None else (files - self.left) / s
        inspector_width = 0.0 if inspector is None else (self.right - inspector) / s
        return round(files_width, 1), round(inspector_width, 1)


def portal_read(namespace, key):
    result = subprocess.run(["gdbus", "call", "--session", "--timeout", "5", "--dest", "org.freedesktop.portal.Desktop",
                             "--object-path", "/org/freedesktop/portal/desktop",
                             "--method", "org.freedesktop.portal.Settings.ReadOne", namespace, key],
                            capture_output=True, text=True, timeout=10)
    return (result.stdout or result.stderr).strip()


def set_motion(desktop_name, enabled):
    """Change the desktop preference and wait until the sources ArcForge reads report it.

    GNOME: the Settings portal enable-animations key. Plasma: the portal
    reduced-motion key and the kdeglobals animation factor, which ArcForge
    rereads after the KConfig change signal. The portal's own
    org.kde.kdeglobals.KDE copy of the factor lagged behind both in run
    48586471598, so it is recorded but not waited for."""
    if desktop_name == "gnome":
        subprocess.run(["gsettings", "set", "org.gnome.desktop.interface", "enable-animations",
                        "true" if enabled else "false"], check=True, timeout=5)
        wanted = {"org.gnome.desktop.interface enable-animations":
                  (lambda: portal_read("org.gnome.desktop.interface", "enable-animations"),
                   ["<%s>" % ("true" if enabled else "false")])}
        informational = {}
    else:
        config = ["--file", "kdeglobals", "--group", "KDE", "--key", "AnimationDurationFactor"]
        subprocess.run(["kwriteconfig6", *config, "--notify", "1" if enabled else "0"], check=True, timeout=5)
        factor = "1" if enabled else "0"
        wanted = {"org.freedesktop.appearance reduced-motion":
                  (lambda: portal_read("org.freedesktop.appearance", "reduced-motion"),
                   ["<uint32 %d>" % (0 if enabled else 1)]),
                  "kreadconfig6 kdeglobals KDE AnimationDurationFactor":
                  (lambda: subprocess.run(["kreadconfig6", *config, "--default", "1"], capture_output=True,
                                          text=True, timeout=5).stdout.strip(),
                   [factor])}
        informational = {"org.kde.kdeglobals.KDE AnimationDurationFactor":
                         lambda: portal_read("org.kde.kdeglobals.KDE", "AnimationDurationFactor")}
    deadline = time.monotonic() + 8
    values = {}
    while time.monotonic() < deadline:
        values = {name: read() for name, (read, _) in wanted.items()}
        if all(any(token == values[name] or token in values[name] for token in tokens)
               for name, (_, tokens) in wanted.items()):
            values.update({name: read() for name, read in informational.items()})
            return values
        time.sleep(0.2)
    raise AssertionError(f"The desktop did not report motion {'enabled' if enabled else 'disabled'}: {values}")


class App:
    def __init__(self, application, output, desktop, archive=None, *, appearance="light", favorites=()):
        self.output = output
        output.mkdir(parents=True)
        portable = output / "portable"
        portable.mkdir()
        home = output / "home"
        for label in ("Desktop", "Documents", "Downloads"):
            (home / label).mkdir(parents=True)
        (portable / "settings.json").write_text(json.dumps({
            "appearance": appearance, "window": {"width": CLIENT[0], "height": CLIENT[1]},
            "pane_sizes": {"favorites": PANES[0], "inspector": PANES[1]},
            "favorite_places": [
                {"label": label, "path": {"encoding": "unix-bytes-hex", "value": os.fsencode(path).hex()}}
                for label, path in favorites
            ],
        }) + "\n")
        environment = dict(os.environ, HOME=str(home), ARCFORGE_PORTABLE_HOME=str(portable),
                           WAYLAND_DEBUG="client", OMP_THREAD_LIMIT="1")
        environment.pop("DISPLAY", None)
        self.trace = output / "wayland-client.log"
        self.log = self.trace.open("wb")
        arguments = [str(application)] + ([str(archive)] if archive else [])
        self.process = subprocess.Popen(arguments, env=environment, stdout=self.log, stderr=self.log)
        self.desktop = desktop

    def alive(self):
        assert self.process.poll() is None, "ArcForge exited during the replay"

    def protocol(self):
        return self.trace.read_text(errors="replace")

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        self.log.close()

    def scale_record(self):
        wire = self.protocol()
        return {
            "buffer_scales": sorted(set(re.findall(r"wl_surface[@#]\d+\.set_buffer_scale\((\d+)\)", wire))),
            "preferred_scales": sorted(set(re.findall(r"wp_fractional_scale_v1[@#]\d+\.preferred_scale\((\d+)\)", wire))),
            "toplevel_configures": re.findall(r"xdg_toplevel[@#]\d+\.configure\((\d+), (\d+),", wire)[-3:],
        }


def wait_for(description, predicate, timeout=25):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.2)
    raise AssertionError(f"Timed out waiting for {description}")


def startup(app, desktop):
    def ready():
        app.alive()
        image = desktop.frame()
        words = ocr(image)
        text = " ".join(word["text"].casefold() for word in words)
        points = toolbar(words)
        if points and "open" in text and "archive" in text:
            return image, points
        return None
    image, points = wait_for("the empty workspace toolbar", ready)
    time.sleep(0.6)
    image = desktop.frame()
    band = points[0][1] + 330 * desktop.scale
    dividers = Dividers(desktop, band, image, points)
    assert dividers.widths() == (float(PANES[0]), float(PANES[1])), dividers.widths()
    return image, points, dividers


def toggles(app, desktop, dividers, points, enabled, report, output):
    s = desktop.scale
    for index, point in enumerate(points):
        for opening in (False, True):
            current, expected = (0.0, float(PANES[index])) if opening else (float(PANES[index]), 0.0)
            measured = dividers.widths()
            assert measured[index] == current, (NAMES[index], opening, measured)
            desktop.move(point)
            time.sleep(0.12)
            desktop.button(True)
            time.sleep(0.05)
            desktop.button(False)
            start = time.monotonic()
            samples = [[0.0, current]]
            middle = None
            while time.monotonic() - start < 0.9:
                measured = dividers.widths()
                assert abs(measured[1 - index] - PANES[1 - index]) <= 0.5, measured
                if measured[index] != samples[-1][1]:
                    samples.append([round((time.monotonic() - start) * 1000, 1), measured[index]])
                if middle is None and 0.2 * PANES[index] < measured[index] < 0.8 * PANES[index]:
                    middle = desktop.frame()
                time.sleep(0.004)
            settled = dividers.widths()
            label = f"{NAMES[index]}-{'open' if opening else 'close'}"
            intermediate = [width for _, width in samples[1:] if width not in (0.0, float(PANES[index]))]
            report.append({"transition": label, "motion_enabled": enabled, "samples_ms_points": samples,
                           "settled_points": settled[index], "other_pane_points": settled[1 - index],
                           "intermediate_widths": len(intermediate)})
            print(f"toggle {label} motion={enabled}: {len(intermediate)} intermediate widths, settled {settled}", flush=True)
            assert settled[index] == expected, (label, samples)
            assert (len(intermediate) >= 2) == enabled, (label, samples)
            if middle is not None and not opening and index == 1:
                middle.save(output / "toggle-inspector-closing.png")
            if not opening and not enabled and index == 0:
                desktop.frame().save(output / "toggle-files-closed.png")
            time.sleep(0.3)


def held_divider(app, desktop, dividers, points, report, output):
    s = desktop.scale
    # The compositor draws the resize cursor into the composed frame, so
    # hold the divider 60 points below the measured band.
    y = dividers.y + 60 * s
    plans = (
        (0, dividers.files0, lambda d: dividers.left + d * s, (190, 60, 440, 60)),
        (1, dividers.inspector0, lambda d: dividers.right - d * s, (300, 60, 320, 60)),
    )
    for index, grab, at, (narrow, closed, reopened, closed_again) in plans:
        name = NAMES[index]
        start = dividers.widths()
        assert start == (float(PANES[0]), float(PANES[1])), start
        steps = []

        def record(stage, distance, frame_name=None):
            time.sleep(0.45)
            image = desktop.frame()
            widths = dividers.widths(image)
            steps.append({"stage": stage, "pointer_distance_points": distance, "widths_points": widths,
                          "button_held": stage != "released"})
            print(f"divider {name} {stage}: {widths}", flush=True)
            if frame_name:
                image.save(output / f"{frame_name}.png")
            return widths

        desktop.move((grab, y))
        time.sleep(0.15)
        desktop.button(True)
        held = True
        try:
            time.sleep(0.12)
            position = (grab, y)
            for stage, distance in (("narrow-while-held", narrow), ("collapsed-while-held", closed),
                                    ("reopened-while-held", reopened), ("collapsed-again-while-held", closed_again)):
                target = (at(distance), y)
                desktop.glide(position, target)
                position = target
                widths = record(stage, distance, f"divider-{name}-{stage}"
                                if stage in ("collapsed-while-held", "reopened-while-held") else None)
                other = widths[1 - index]
                assert other == start[1 - index], (stage, widths)
                if stage.startswith("collapsed"):
                    assert widths[index] == 0.0, (stage, widths)
                elif stage == "narrow-while-held":
                    assert 0 < widths[index] < PANES[index] and abs(widths[index] - narrow) <= 2, (stage, widths)
                else:
                    assert abs(widths[index] - reopened) <= 2, (stage, widths)
            desktop.button(False)
            held = False
            widths = record("released", closed_again)
            assert widths[index] == 0.0, widths
            desktop.click(points[index])
            time.sleep(0.9)
            restored = dividers.widths()
            image = desktop.frame()
            image.save(output / f"divider-{name}-restored.png")
            steps.append({"stage": "restored-from-toolbar", "widths_points": restored, "button_held": False})
            print(f"divider {name} restored: {restored}", flush=True)
            assert restored == start, (restored, start)
        finally:
            if held:
                desktop.button(False)
        report.append({"pane": name, "start_points": start[index], "steps": steps})


def visible_entries(words):
    found = {}
    for word in words:
        match = re.fullmatch(r"entry-(\d{3})\.txt", word["text"].strip("|[]()"))
        if match:
            found[int(match[1])] = word
    return dict(sorted(found.items()))


def list_entries(image, words, scale):
    """Read the entry rows under the Name header as one text block.

    Sparse OCR of the whole frame splits names such as entry-113.txt at the
    narrow digits, mostly in selected rows. Merge a block read of the Name
    column in gray and inverted gray."""
    found = visible_entries(words)
    headers = [w for w in words if w["text"] == "Name"]
    if headers:
        header = min(headers, key=lambda w: w["y"])
        region = (max(0, header["x"] - 40 * scale), header["y"] + header["h"] + 2 * scale,
                  min(image.width, header["x"] + 220 * scale), min(image.height, header["y"] + 640 * scale))
        gray = image.convert("L")
        for variant in (gray, ImageOps.invert(gray)):
            found = {**visible_entries(ocr(variant, region, psm="6")), **found}
    return dict(sorted(found.items()))


def selected_count(words):
    for word, following in zip(words, words[1:]):
        if following["text"].casefold().startswith("selected") and word["line"] == following["line"] \
                and re.fullmatch(r"\d+", word["text"].replace(",", "")):
            return int(word["text"].replace(",", ""))
    return 0


MOTION = re.compile(r"wl_pointer[@#]\d+\.motion\(\d+, (-?[\d.]+), (-?[\d.]+)\)")
RELEASE = re.compile(r"wl_pointer[@#]\d+\.button\(\d+, \d+, 272, 0\)")


def marquee(app, desktop, archive_hash, archive, report, output):
    s = desktop.scale

    def read():
        app.alive()
        image = desktop.frame()
        return image, ocr(image)

    def loaded():
        image, words = read()
        menu = next((w for w in words if w["text"] == "File"), None)
        return (image, words, menu) if menu and len(visible_entries(words)) >= 8 else None

    image, words, menu = wait_for("the archive outline", loaded)
    image.save(output / "marquee-open.png")
    entries = list_entries(image, words, s)
    # Choose the gesture from the unselected outline. After the first drag,
    # white-on-blue names can leave only two readable rows. The viewport
    # stays put even though scrolling changes which files occupy those rows.
    anchors = sorted(entries.values(), key=lambda word: word["y"])
    first, last = min(entries), max(entries)
    visible = last - first + 1
    # The menu bar sits just below the window caption. Release above it,
    # and below the window near the bottom of the nested output, which
    # starts at the top left of the X screen.
    above = max(8 * s, menu["y"] - 60 * s)
    below = OUTPUT[1] * s - 10 * s
    crop = (0, menu["y"] - 10 * s, desktop.size[0], entries[last]["y"] + 40 * s)
    configures = re.findall(r"xdg_toplevel[@#]\d+\.configure\((\d+), (\d+),", app.protocol())
    surface_height = next((int(h) for w, h in reversed(configures) if int(h) > 0), None)
    results = {"visible_rows": visible, "release_above_y": above, "release_below_y": below,
               "configured_surface_points": surface_height}

    def drag(direction):
        image, words = read()
        shown = list_entries(image, words, s)
        assert shown, f"No visible entry before the {direction} drag"
        start = anchors[1] if direction == "down" else anchors[-2]
        press = (start["x"] + start["w"] + 90 * s, center(start)[1])
        inside = (press[0] + 20 * s, center(anchors[len(anchors) // 2])[1])
        outside = (inside[0], below if direction == "down" else above)
        offset = len(app.protocol())
        desktop.move(press)
        time.sleep(0.2)
        desktop.button(True)
        held = True
        try:
            time.sleep(0.12)
            desktop.glide(press, inside)
            time.sleep(0.35)
            inside_image = desktop.frame()
            desktop.glide(inside, outside)
            time.sleep(2.5)
            held_image = desktop.frame()
            desktop.button(False)
            held = False
        finally:
            if held:
                desktop.button(False)
        time.sleep(0.5)
        released_image = desktop.frame()
        time.sleep(0.8)
        later = desktop.frame()
        app.alive()
        # OCR can take longer than the gesture on a loaded runner. It must
        # neither prolong autoscroll nor shift the post-release samples.
        inside_image.save(output / f"marquee-{direction}-inside.png")
        held_image.save(output / f"marquee-{direction}-held-outside.png")
        released_image.save(output / f"marquee-{direction}-released-outside.png")
        inside_count = selected_count(ocr(inside_image))
        held_count = selected_count(ocr(held_image))
        released_words = ocr(released_image)
        released_entries = list_entries(released_image, released_words, s)
        released_count = selected_count(released_words)
        stable = released_image.crop(crop).tobytes() == later.crop(crop).tobytes()
        wire = app.protocol()[offset:]
        release = RELEASE.search(wire)
        motions = [(float(x), float(y)) for x, y in MOTION.findall(wire[:release.start()] if release else wire)]
        release_y = motions[-1][1] if motions else None
        record = {"direction": direction, "press": press, "inside_point": inside, "release_point": outside,
                  "selected_inside": inside_count, "selected_while_held_outside": held_count,
                  "selected_after_release": released_count,
                  "first_visible_before": min(shown), "first_visible_after_release": min(released_entries or [-1]),
                  "client_unchanged_800ms_after_release": stable,
                  "wayland_release_seen": bool(release), "last_surface_motion_before_release": motions[-1] if motions else None}
        print(f"marquee {direction}: {record}", flush=True)
        results[direction] = record
        assert release and release_y is not None, f"No Wayland release after the {direction} drag"
        if direction == "down":
            assert surface_height and release_y > surface_height, (release_y, surface_height)
            assert record["first_visible_after_release"] > min(shown), record
        else:
            assert release_y < 0, release_y
            assert 0 <= record["first_visible_after_release"] < min(shown), record
        assert stable, f"Selection or scrolling changed after the {direction} release"
        assert released_count >= held_count > inside_count > 2 and released_count > inside_count + 3, record

    drag("down")
    time.sleep(0.5)
    drag("up")
    report.update(results)
    report["fixture_unchanged"] = hashlib.sha256(archive.read_bytes()).hexdigest() == archive_hash
    assert report["fixture_unchanged"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--desktop", choices=("gnome", "plasma"), required=True)
    parser.add_argument("--scale", type=int, default=2)
    parser.add_argument("--source", required=True)
    parser.add_argument("--motion", choices=("enabled", "disabled"), required=True)
    options = parser.parse_args()
    if not os.environ.get("WAYLAND_DISPLAY") or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Run inside the disposable nested Wayland desktop on a hosted runner.")
    output = options.output.resolve()
    output.mkdir(parents=True)
    desktop = Desktop(options.scale)
    enabled = options.motion == "enabled"
    archive_hash = hashlib.sha256(options.archive.read_bytes()).hexdigest()
    with options.application.open("rb") as executable:
        application_hash = hashlib.file_digest(executable, "sha256").hexdigest()
    report = {"status": "failed", "source": options.source, "binary_sha256": application_hash,
              "desktop": options.desktop, "scale": options.scale, "outer_pixels": desktop.size,
              "requested_client_points": CLIENT, "pane_points": PANES, "motion_enabled": enabled,
              "fixture_sha256": archive_hash, "toggles": [], "dividers": [], "marquee": {}}
    try:
        report["portal_motion"] = set_motion(options.desktop, enabled)
        for phase in ("toggles", "dividers"):
            app = App(options.application, output / phase, desktop)
            try:
                image, points, dividers = startup(app, desktop)
                if phase == "toggles":
                    image.save(output / "empty-startup.png")
                report.setdefault("calibration", {})[phase] = dividers.calibration()
                report.setdefault("toolbar_points", {})[phase] = points
                if phase == "toggles":
                    toggles(app, desktop, dividers, points, enabled, report["toggles"], output)
                else:
                    held_divider(app, desktop, dividers, points, report["dividers"], output)
                report.setdefault("wayland", {})[phase] = app.scale_record()
            finally:
                app.close()
        app = App(options.application, output / "marquee", desktop, options.archive)
        try:
            marquee(app, desktop, archive_hash, options.archive, report["marquee"], output)
            report["wayland"]["marquee"] = app.scale_record()
        finally:
            app.close()
        scales = {value for record in report["wayland"].values() for value in record["buffer_scales"]}
        fractional = {value for record in report["wayland"].values() for value in record["preferred_scales"]}
        assert str(options.scale) in scales or str(120 * options.scale) in fractional, report["wayland"]
        report["status"] = "passed"
    finally:
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"{options.desktop} replay passed with motion {options.motion}", flush=True)


if __name__ == "__main__":
    main()
