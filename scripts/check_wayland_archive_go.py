"""Exercise the archive Go menu through a disposable Wayland desktop nested in X11."""

import argparse
import csv
import ctypes
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import time
import zipfile

import pyatspi


MARKERS = {
    "root": "RootOnly.txt",
    "shelf": "ShelfOnly.txt",
    "branch": "BranchOnly.txt",
}


def wait(description, predicate):
    until = time.monotonic() + 16
    while time.monotonic() < until:
        if result := predicate():
            return result
        time.sleep(0.10)
    raise AssertionError(f"Timed out waiting for {description}")


def walk(node, depth=0):
    yield node
    if depth < 14:
        for index in range(min(node.childCount, 200)):
            try:
                child = node.getChildAtIndex(index)
                if child is not None:
                    yield from walk(child, depth + 1)
            except (RuntimeError, LookupError):
                continue


def find(root, name, role=None):
    return next((node for node in walk(root)
                 if node.name == name and (role is None or node.getRoleName() == role)), None)


def editor_values(root, focused_only=False):
    for node in walk(root):
        if node.getRoleName() not in ("entry", "text"):
            continue
        state = node.getState()
        if state.contains(pyatspi.STATE_EDITABLE) and (not focused_only or state.contains(pyatspi.STATE_FOCUSED)):
            try:
                yield node.queryText().getText(0, -1)
            except NotImplementedError:
                continue


def keys(*chords):
    subprocess.run(["xdotool", "key", "--clearmodifiers", *chords], check=True, timeout=5)


def snapshot(path):
    subprocess.run(["import", "-window", "root", str(path)], check=True, timeout=6)


def tokens(output):
    image = output / "latest.png"
    ocr_image = output / "recognition.png"
    snapshot(image)
    # The accent and weak disabled-menu colors are retained in the saved PNG.
    # Binarization affects the OCR input only.
    subprocess.run(["convert", str(image), "-resize", "200%", "-colorspace", "Gray",
                    "-threshold", "78%", str(ocr_image)], check=True, timeout=6)
    tsv = subprocess.check_output(["tesseract", str(ocr_image), "stdout", "--psm", "11", "tsv"],
                                 text=True, stderr=subprocess.DEVNULL, timeout=7)
    for record in csv.DictReader(tsv.splitlines(), delimiter="\t"):
        if record["text"]:
            yield (record["text"].casefold(),
                   (int(record["left"]) + int(record["width"]) // 2) // 2,
                   (int(record["top"]) + int(record["height"]) // 2) // 2)


def locate(output, name, limits):
    left, top, right, bottom = limits
    return next(((x, y) for word, x, y in tokens(output)
                 if word.partition(".")[0] == name.casefold().partition(".")[0] and left < x < right and top < y < bottom), None)


def click(point, clicks=1):
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
    xtest.XTestFakeMotionEvent.argtypes = [
        ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong,
    ]
    xtest.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]
    display = x11.XOpenDisplay(None)
    assert display, "Cannot connect to the outer X11 display"
    try:
        assert xtest.XTestFakeMotionEvent(display, -1, *point, 0)
        x11.XSync(display, False)
        time.sleep(0.10)
        for index in range(clicks):
            if index:
                time.sleep(0.095)
            assert xtest.XTestFakeButtonEvent(display, 1, True, 0)
            x11.XSync(display, False)
            time.sleep(0.06)
            assert xtest.XTestFakeButtonEvent(display, 1, False, 0)
            x11.XSync(display, False)
    finally:
        x11.XCloseDisplay(display)


def run(application, output, width):
    output.mkdir()
    settings = output / "portable"
    settings.mkdir()
    profile = {"appearance": "light", "window": {"width": width, "height": 700}}
    (settings / "settings.json").write_text(json.dumps(profile) + "\n")
    fixture = output / "FolderNav.zip"
    with zipfile.ZipFile(fixture, "x") as archive:
        for path in ("RootOnly.txt", "Shelf/ShelfOnly.txt", "Shelf/Branch/BranchOnly.txt"):
            entry = zipfile.ZipInfo(path, (2026, 1, 15, 10, 30, 0))
            archive.writestr(entry, b"ArcForge Wayland preview proof.\n")
    digest = hashlib.sha256(fixture.read_bytes()).digest()
    protocol = output / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY")
    results = {"status": "failed", "source_commit": os.environ["PRODUCT_SHA"],
               "desktop": os.environ["XDG_CURRENT_DESKTOP"], "architecture": platform.machine(),
               "client_width_requested": width, "stages": []}
    desktop = pyatspi.Registry.getDesktop(0)

    def application_tree():
        return next((app for app in desktop if find(app, MARKERS["root"], "table row")), None)

    def capture(name, *locations, **extra):
        expected = {MARKERS[location] for location in locations}
        wait(f"archive table containing {sorted(expected)}", lambda: {
            name for name in MARKERS.values() if find(root, name, "table row")
        } == expected)
        snapshot(output / (name + ".png"))
        results["stages"].append({"capture": name + ".png", "visible_markers": sorted(expected), **extra})

    def select_folder(name):
        point = wait(f"the {name} row to be visible", lambda: locate(output, name, (270, 125, 1090, 780)))
        click(point)
        wait(f"the {name} row to be selected", lambda: (
            (row := find(root, name, "table row")) and row.getState().contains(pyatspi.STATE_SELECTED)
        ))

    def open_go(item):
        x, y = wait("the Go heading", lambda: locate(output, "go", (150, 40, 750, 230)))
        keys("alt+g")
        return wait(f"{item} in the composed Go menu", lambda: locate(
            output, item, (x - 45, y + 47, x + 180, y + 160)
        ))

    with protocol.open("wb") as log:
        app = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            root = wait("ArcForge's archive table", application_tree)
            select_folder("Shelf")
            open_folder = open_go("open")
            capture("01-go-with-folder-selected", "root")
            click(open_folder)
            capture("02-menu-opened-shelf", "shelf")
            select_folder("Branch")
            keys("Return")
            capture("03-enter-opened-branch", "branch")

            keys("ctrl+f")
            subprocess.run(["xdotool", "type", "only"], check=True, timeout=5)
            wait("a focused archive search", lambda: "only" in editor_values(root, focused_only=True))
            keys("alt+Up", "End", "x")
            wait("search still owns the keyboard", lambda: "onlyx" in editor_values(root, focused_only=True))
            keys("BackSpace")
            wait("the original search query", lambda: "only" in editor_values(root, focused_only=True))
            capture("04-search-kept-shortcut-focus", "branch", focused_query="only")
            click(open_go("enclosing"))
            wait("the query preserved after Go", lambda: "only" in editor_values(root))
            capture("05-menu-ascended-during-search", "shelf", "branch", preserved_query="only")
            keys("ctrl+f")
            wait("the query editor regains focus", lambda: "only" in editor_values(root, focused_only=True))
            keys("ctrl+a", "BackSpace")
            wait("the focused query is empty", lambda: "" in editor_values(root, focused_only=True))
            wait("search is cleared and the nested match is hidden", lambda: (
                not find(root, MARKERS["branch"], "table row") and find(root, MARKERS["shelf"], "table row")
            ))

            marker = MARKERS["shelf"]
            click(wait("the Shelf file row", lambda: locate(output, marker, (270, 125, 1090, 780))))
            wait("the Shelf file is selected", lambda: (
                (row := find(root, marker, "table row")) and row.getState().contains(pyatspi.STATE_SELECTED)
            ))
            wait("the selected preview content", lambda: locate(output, "proof", (930, 200, 1450, 720)))
            capture("06-inspector-after-navigation", "shelf", preview_text_visible=True)
            keys("alt+Up")
            capture("07-alt-up-ascended-to-root", "root")
            keys("alt+Left")
            capture("08-back-revisited-shelf", "shelf")
            assert hashlib.sha256(fixture.read_bytes()).digest() == digest, "Fixture changed on disk"
            trace = protocol.read_bytes()
            assert re.search(rb"wl_keyboard[@#]\d+\.key\(", trace), "Missing native Wayland key event"
            assert re.search(rb"wl_pointer[@#]\d+\.button\(", trace), "Missing native Wayland click"
            results.update(status="passed", source_unchanged=True, native_wayland=True)
        except Exception as error:
            results["failure"] = str(error)
            snapshot(output / "failure.png")
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(results, indent=2) + "\n")
            if app.poll() is None:
                app.terminate()
                try:
                    app.wait(5)
                except subprocess.TimeoutExpired:
                    app.kill()
                    app.wait(5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("application", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--width", type=int, default=1180)
    options = parser.parse_args()
    if os.environ.get("XDG_SESSION_TYPE") != "wayland" or not all(
          os.environ.get(variable) for variable in ("DISPLAY", "WAYLAND_DISPLAY", "PRODUCT_SHA")):
        parser.error("Use an isolated Wayland desktop nested in X11 and set PRODUCT_SHA.")
    run(options.application, options.output, options.width)


if __name__ == "__main__":
    main()
