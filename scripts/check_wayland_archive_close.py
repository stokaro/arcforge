"""Replay the Close Archive workflow with native input and dialogs on Wayland."""

import argparse
import csv
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import time
import zipfile


def keys(*names):
    subprocess.run(["xdotool", "key", "--clearmodifiers", *names], check=True, timeout=5)


def click(point):
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    xtest.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
    xtest.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
    display = x11.XOpenDisplay(None)
    assert display, "Unable to open the outer X11 test display"
    try:
        assert xtest.XTestFakeMotionEvent(display, -1, *point, 0)
        x11.XSync(display, False)
        # The nested compositor sees movement, press and release on separate dispatches.
        time.sleep(0.13)
        assert xtest.XTestFakeButtonEvent(display, 1, True, 0)
        x11.XSync(display, False)
        time.sleep(0.08)
        assert xtest.XTestFakeButtonEvent(display, 1, False, 0)
        x11.XSync(display, False)
    finally:
        x11.XCloseDisplay(display)


def active_helper(process, expected):
    """Check which native alert process the running ArcForge starts."""
    child_ids = set()
    for task in Path(f"/proc/{process.pid}/task").glob("*/children"):
        try:
            child_ids.update(task.read_text().split())
        except FileNotFoundError:
            continue
    for child in child_ids:
        try:
            if Path(os.readlink(f"/proc/{child}/exe")).name == expected:
                return int(child)
        except FileNotFoundError:
            continue
    return None


class Observation:
    def __init__(self, process, output, report):
        self.process = process
        self.output = output
        self.report = report
        self.image = output / "last-frame.png"

    def wait(self, name, require, exclude=(), capture=False, region=None):
        deadline = time.monotonic() + 22
        while time.monotonic() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError(f"ArcForge exited {self.process.returncode}")
            subprocess.run(["import", "-window", "root", str(self.image)], check=True, timeout=6)
            command = ["tesseract", str(self.image), "stdout", "--psm", "11", "tsv"]
            if region:
                crop = subprocess.check_output([
                    "convert", str(self.image), "-crop", region, "+repage", "-resize", "200%", "png:-",
                ], timeout=5)
                command[1] = "stdin"
                result = subprocess.check_output(command, input=crop, stderr=subprocess.DEVNULL, timeout=6).decode()
            else:
                result = subprocess.check_output(command, text=True, stderr=subprocess.DEVNULL, timeout=6)
            lines = {}
            for row in csv.DictReader(result.splitlines(), delimiter="\t"):
                if row["text"]:
                    line = tuple(row[key] for key in ("page_num", "block_num", "par_num", "line_num"))
                    lines.setdefault(line, []).append(row)
            strings = [" ".join(row["text"] for row in line).casefold() for line in lines.values()]
            text = " ".join(strings).replace("’", "'")
            self.report["last_stage"] = name
            self.report["last_text"] = text
            if all(word.casefold() in text for word in require) and all(word.casefold() not in text for word in exclude):
                if capture:
                    shutil.copyfile(self.image, self.output / f"{name}.png")
                    self.report["frames"].append(name)
                return lines.values()
            time.sleep(0.12)
        raise AssertionError(f"Missing expected scene {name!r}: wanted {require}, absent {exclude}")

    def label(self, token, lines, bounds):
        """Locate a rendered label in the scope of the intended control."""
        target = token.casefold()
        left, top, right, bottom = bounds
        points = []
        for line in lines:
            tokens = [re.sub(r"[^a-z0-9'.]", "", row["text"].casefold().replace("’", "'")) for row in line]
            for index in range(len(tokens)):
                label = target.split()
                if tokens[index:index + len(label)] != label:
                    continue
                selected = line[index:index + len(label)]
                x0 = int(selected[0]["left"])
                x1 = int(selected[-1]["left"]) + int(selected[-1]["width"])
                x = (x0 + x1) // 2
                y = int(selected[0]["top"]) + int(selected[0]["height"]) // 2
                if left <= x <= right and top <= y <= bottom:
                    points.append((x, y))
        if not points:
            raise AssertionError(f"Could not locate rendered {token!r} in {bounds}")
        # The explanation can repeat the action label above the button row.
        return max(points, key=lambda point: point[1])


def run(options):
    output = options.output.resolve()
    settings = output / "portable"
    settings.mkdir(parents=True)
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 1140, "height": 740},
        "pane_sizes": {"favorites": 180, "inspector": 300},
    }) + "\n")
    fixture = output / "CloseReplay.zip"
    with zipfile.ZipFile(fixture, "x") as archive:
        for name in ("KeepMarker.txt", "RemoveMarker.txt"):
            entry = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, b"ArcForge synthetic close workflow.\n")
    original = hashlib.sha256(fixture.read_bytes()).digest()
    report = {"status": "failed", "source_commit": options.source,
              "desktop": os.environ["XDG_CURRENT_DESKTOP"], "platform": platform.platform(),
              "input": "XTEST to the nested compositor", "frames": [], "alert_helper": options.helper}
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    with (output / "wayland-client.log").open("wb") as trace:
        app = subprocess.Popen([options.application, fixture], env=env, stdout=trace, stderr=subprocess.STDOUT)
        screen = Observation(app, output, report)
        rows = ("keepmarker.txt", "removemarker.txt")
        confirm = ("save the changes", "don't save", "cancel")
        hidden = ("removemarker.txt", "save the changes")

        try:
            initial = screen.wait("01-original-rows", rows, ("screen lock disabled",), capture=True)
            row_point = screen.label("removemarker.txt", initial, (190, 100, 1200, 485))
            parent_menu = screen.label("file", initial, (0, 40, 350, 190))
            click(row_point)
            screen.wait("select the row", ("1 selected",))
            keys("Delete")
            screen.wait("02-staged-removal", ("keepmarker.txt",), hidden, capture=True)
            keys("ctrl+w")
            screen.wait("03-native-unsaved-alert", confirm, capture=True)
            assert active_helper(app, options.helper), "Unexpected native dialog provider"
            # A click aimed at the document while the prompt owns it must leave the prompt open.
            click(parent_menu)
            screen.wait("owned prompt after a parent click", confirm, ("close archive",))
            assert active_helper(app, options.helper), "Parent click dismissed the native dialog"

            keys("Escape")
            screen.wait("04-after-escape", ("keepmarker.txt",), hidden + ("close archive",), capture=True)
            assert active_helper(app, options.helper) is None
            keys("ctrl+z")
            undo = screen.wait("05-undo-after-focus-return", rows, ("save the changes",), capture=True)
            assert hashlib.sha256(fixture.read_bytes()).digest() == original

            click(screen.label("removemarker.txt", undo, (190, 100, 1200, 485)))
            screen.wait("select the restored row", ("1 selected",))
            keys("Delete")
            screen.wait("stage removal again", ("keepmarker.txt",), hidden)
            keys("alt+f")
            menu = screen.wait("06-file-close-command", ("close archive",), capture=True)
            click(screen.label("close archive", menu, (0, 40, 750, 700)))
            second_alert = screen.wait("choose Don't Save", confirm)
            assert active_helper(app, options.helper), "File menu used an unexpected alert provider"
            click(screen.label("don't save", second_alert, (300, 225, 1250, 800)))
            screen.wait("07-archive-closed-window-still-open", ("open archive",), rows + ("save the changes",), capture=True)
            assert hashlib.sha256(fixture.read_bytes()).digest() == original
            assert b"wl_keyboard" in (output / "wayland-client.log").read_bytes()
            report["source_unchanged"] = True
            report["status"] = "captured"
        finally:
            if report["status"] == "captured":
                report.pop("last_text", None)
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(3)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait(3)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--helper", required=True)
    if os.environ.get("XDG_SESSION_TYPE") != "wayland" or not all(
        os.environ.get(name) for name in ("DISPLAY", "WAYLAND_DISPLAY")
    ):
        parser.error("Use an isolated Wayland desktop nested in X11")
    run(parser.parse_args())
