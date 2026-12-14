"""Replay archive selection with native Wayland input on GNOME or Plasma."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_go import keys, wait, walk
from check_wayland_pane_replay import App, Desktop, ocr
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool


NAMES = tuple(f"Entry {index:02}.txt" for index in range(1, 9))
ARCHIVE_NAME = "Archive selection.zip"
TITLE = f"{ARCHIVE_NAME} — ArcForge"
PARK = (1430, 450)
ORIGIN_PROBE = (720, 450)
POINTER = re.compile(r"wl_pointer[@#]\d+\.enter\(\d+, wl_surface[@#](\d+), (-?[\d.]+), (-?[\d.]+)\)")


FOCUS_WINDOW = """
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk

app = Gtk.Application(application_id="org.stokaro.ArcForge.SelectionProbe")


def show(application):
    window = Gtk.ApplicationWindow(application=application, title="Selection focus probe")
    window.set_default_size(240, 100)
    window.set_child(Gtk.Label(label="Focus probe"))
    window.connect("notify::is-active", lambda target, _: print(
        "active" if target.is_active() else "inactive", flush=True))
    window.present()


app.connect("activate", show)
app.run([])
"""


def focus_elsewhere(desktop, output, archive_focused):
    log_path = output / "focus-window.log"
    environment = {**os.environ, "GDK_BACKEND": "wayland"}
    environment.pop("DISPLAY", None)
    with log_path.open("wb") as log:
        helper = subprocess.Popen([sys.executable, "-B", "-c", FOCUS_WINDOW], env=environment,
                                  stdout=log, stderr=subprocess.STDOUT)
    try:
        def helper_focused():
            return (helper.poll() is None and not archive_focused()
                    and log_path.read_text(errors="replace").splitlines()[-1:] == ["active"])

        def helper_ready():
            assert helper.poll() is None, "The focus window exited"
            if helper_focused():
                return True, None
            words = ocr(desktop.frame())
            label = next((first for first, second in zip(words, words[1:])
                          if first["text"] == "Focus" and second["text"] == "probe"
                          and first["line"] == second["line"]), None)
            return (False, label) if label else None

        active, label = wait("the second native window", helper_ready)
        if not active:
            desktop.click((label["x"] + label["w"] // 2, label["y"] + label["h"] // 2))
        wait("the second window to gain focus and the archive to lose it", helper_focused)
        return helper
    except BaseException:
        stop_focus_window(helper)
        raise


def stop_focus_window(helper):
    if helper.poll() is None:
        helper.terminate()
        try:
            helper.wait(timeout=5)
        except subprocess.TimeoutExpired:
            helper.kill()
            helper.wait(timeout=5)


def row_nodes(accessibility):
    app = next((node for node in accessibility if node.name == "arcforge"), None)
    if app is None:
        return {}
    return {row.name: row for row in walk(app) if row.getRoleName() == "table row" and row.name in NAMES}


def pointer_position(desktop, app, surface, screen_point):
    # Enter the ArcForge surface anew so Mutter reports the pointer's actual
    # client position. AT-SPI supplies window-relative bounds under Wayland.
    desktop.move(PARK)
    time.sleep(0.35)
    trace = app.trace.stat().st_size
    desktop.move(screen_point)

    def entered():
        with app.trace.open(errors="replace") as stream:
            stream.seek(trace)
            moves = POINTER.findall(stream.read())
        if moves and moves[-1][0] == surface:
            return tuple(round(float(value)) for value in moves[-1][1:])
        return None

    return wait(f"pointer entering the archive at {screen_point}", entered)


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    if session not in {"gnome", "plasma"} or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("Start a disposable GNOME or Plasma session with run_linux_desktop_replay.sh.")
    output.mkdir()
    fixture = output / ARCHIVE_NAME
    with ZipFile(fixture, "x") as archive:
        for name in NAMES:
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"Native selection fixture: {name}\n")
    original = fixture.read_bytes()
    with application.open("rb") as file:
        binary = hashlib.file_digest(file, "sha256").hexdigest()
    desktop = Desktop(scale=1)
    report = {"source": source, "binary_sha256": binary, "session": session, "outer_pixels": desktop.size,
              "fixture_sha256": hashlib.sha256(original).hexdigest(), "checks": [], "status": "failed"}
    app = None
    accessibility = None

    def selected():
        return tuple(sorted(name for name, row in row_nodes(accessibility).items()
                            if row.getState().contains(pyatspi.STATE_SELECTED)))

    def window():
        app.alive()
        return window_state(app.trace).get(TITLE, {})

    def record(label, expected, *, focused=True, overview=False):
        wait(f"{label}, saw {selected()}, expected {expected}", lambda: selected() == expected)
        desktop.move(PARK)
        time.sleep(0.25)

        def ready_frame():
            image = desktop.frame()
            if overview and "archive info" not in " ".join(item["text"] for item in ocr(image)).casefold():
                return None
            return image

        assert window()["keyboard_focus"] is focused
        frame = wait(f"the Inspector overview in {label}", ready_frame) if overview else desktop.frame()
        recorded = selected()
        keyboard_focus = window()["keyboard_focus"]
        assert set(row_nodes(accessibility)) == set(NAMES)
        assert recorded == expected and keyboard_focus is focused, (label, recorded, keyboard_focus)
        filename = f"{len(report['checks']) + 1:02}-{label}.png"
        frame.save(output / filename)
        report["checks"].append({"step": label, "selected": recorded, "keyboard_focus": keyboard_focus,
                                 "capture": filename})
        return frame

    try:
        app = App(application, output / "application", desktop, fixture)
        accessibility = pyatspi.Registry.getDesktop(0)
        wait("the archive window to take keyboard focus", lambda: window().get("keyboard_focus"))
        rows = wait("eight visible accessible archive rows", lambda: found if len(found := row_nodes(accessibility)) == len(NAMES) else None)
        surface = window()["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
        boxes = {name: rows[name].queryComponent().getExtents(pyatspi.WINDOW_COORDS) for name in NAMES}
        assert all(box.width > 0 and box.height > 0 for box in boxes.values())
        last = boxes[NAMES[-1]]
        assert list(sorted(NAMES, key=lambda name: boxes[name].y)) == list(NAMES)

        def screen_for(point):
            return tuple(value + offset for value, offset in zip(point, origin))

        def click(point, modifier=None):
            actual = pointer_position(desktop, app, surface, screen_for(point))
            assert all(abs(expected - observed) <= 1 for expected, observed in zip(point, actual)), (point, actual)
            if modifier:
                xdotool("keydown", modifier)
            try:
                desktop.button(True)
                time.sleep(0.08)
                desktop.button(False)
            finally:
                if modifier:
                    xdotool("keyup", modifier)

        def click_row(index, modifier=None):
            box = boxes[NAMES[index]]
            click((box.x + min(60, box.width // 2), box.y + box.height // 2), modifier)

        click_row(0)
        record("single", NAMES[:1])
        click_row(3, "Shift_L")
        record("shift-range", NAMES[:4])
        click_row(5, "Control_L")
        record("ctrl-add", (*NAMES[:4], NAMES[5]))
        click_row(5, "Control_L")
        active = record("ctrl-remove", NAMES[:4])
        focus_window = focus_elsewhere(desktop, output, lambda: window()["keyboard_focus"])
        try:
            inactive = record("inactive-selection", NAMES[:4], focused=False)
            points = {}
            for label, name in (("selected", NAMES[0]), ("unselected", NAMES[4])):
                box = boxes[name]
                points[label] = screen_for((box.x + 10, box.y + box.height // 2))
            report["selection_colors"] = {
                label: {kind: frame.getpixel(point) for kind, frame in (("active", active), ("inactive", inactive))}
                for label, point in points.items()
            }
            colors = report["selection_colors"]
            assert colors["unselected"]["active"] == colors["unselected"]["inactive"], colors
            assert colors["selected"]["inactive"] != colors["unselected"]["inactive"], colors
        finally:
            stop_focus_window(focus_window)
        wait("the archive to regain keyboard focus", lambda: window()["keyboard_focus"])
        keys("ctrl+a")
        record("select-all", NAMES)
        click((last.x + min(60, last.width // 2), last.y + 3 * last.height))
        record("blank-space-deselect", (), overview=True)
        report["overview_after_deselection"] = True
        report["wayland"] = app.scale_record()
        assert fixture.read_bytes() == original
        report["status"] = "passed"
    except Exception as error:
        report["failure"] = str(error)
        if accessibility is not None:
            report["last_selection"] = selected()
        desktop.frame().save(output / "failure.png")
        raise
    finally:
        if app is not None:
            app.close()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
