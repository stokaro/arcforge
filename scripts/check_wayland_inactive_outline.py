"""Verify keyboard disclosure and inactive archive focus on GNOME and Plasma."""

import hashlib
import json
import os
from pathlib import Path
import sys
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, PARK, focus_elsewhere, pointer_position, stop_focus_window
from check_wayland_archive_go import keys, wait, walk
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state

ARCHIVE = "Disclosure.zip"
TITLE = f"{ARCHIVE} — ArcForge"
FOLDER = "Documents"
CHILD = "Guide.txt"
LOOSE = "Loose.txt"


def check_appearance(application, output, desktop, accessibility, fixture, appearance, report):
    output.mkdir()
    app = App(application, output / "application", desktop, fixture, appearance=appearance)

    def state():
        app.alive()
        return window_state(app.trace).get(TITLE, {})

    def focused():
        return state().get("keyboard_focus", False)

    def accessible(name, role=None):
        workspace = next((child for child in accessibility if child.name == "arcforge"), None)
        if workspace is None:
            return None
        return next((child for child in walk(workspace)
                     if child.name == name and (role is None or child.getRoleName() == role)
                     and child.getState().contains(pyatspi.STATE_SHOWING)), None)

    def selection():
        selected = set()
        for name in (FOLDER, CHILD, LOOSE):
            row = accessible(name, "table row")
            if row and row.getState().contains(pyatspi.STATE_SELECTED):
                selected.add(name)
        return selected == {FOLDER}

    def collapsed():
        return accessible(f"Expand {FOLDER}") and not accessible(CHILD, "table row")

    def expanded():
        return accessible(f"Collapse {FOLDER}") and accessible(CHILD, "table row")

    def capture(name, condition):
        wait(name, condition)
        desktop.move(PARK)
        image = desktop.frame()
        assert condition(), f"The archive changed during {name}."
        image.save(output / f"{name}.png")
        return image

    helper = None
    try:
        folder = wait("the active workspace and Documents row",
                      lambda: accessible(FOLDER, "table row") if focused() else None)
        wait("the initially collapsed Documents folder", collapsed)
        surface = state()["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
        bounds = folder.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (bounds.x + 82, bounds.y + bounds.height // 2)
        screen_point = tuple(value + offset for value, offset in zip(point, origin))
        actual = pointer_position(desktop, app, surface, screen_point)
        assert all(abs(expected - observed) <= 1 for expected, observed in zip(point, actual)), (point, actual)
        desktop.click(screen_point)
        capture("01-active-collapsed", lambda: focused() and selection() and collapsed())

        keys("Right")
        active = capture("02-active-expanded", lambda: focused() and selection() and expanded())
        loose = accessible(LOOSE, "table row").queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        points = {
            "selected": (origin[0] + bounds.x + 135, origin[1] + bounds.y + bounds.height // 2),
            "unselected": (origin[0] + loose.x + 135, origin[1] + loose.y + loose.height // 2),
        }
        helper = focus_elsewhere(desktop, output, focused)
        inactive = capture("03-inactive-expanded", lambda: not focused() and selection() and expanded())
        colors = {label: {"active": active.getpixel(point), "inactive": inactive.getpixel(point)}
                  for label, point in points.items()}
        assert colors["unselected"]["active"] == colors["unselected"]["inactive"], colors
        assert colors["selected"]["inactive"] != colors["unselected"]["inactive"], colors

        stop_focus_window(helper)
        helper = None
        wait("focus back in the same expanded archive", lambda: focused() and selection() and expanded())
        keys("Left")
        wait("Left closes Documents and preserves its selection", lambda: focused() and selection() and collapsed())
        report.update(selected=FOLDER, child=CHILD, selection_preserved=True,
                      keyboard_expanded=True, inactive_expanded=True,
                      focus_restored=True, keyboard_collapsed=True, colors=colors,
                      captures=["01-active-collapsed.png", "02-active-expanded.png", "03-inactive-expanded.png"],
                      wayland=app.scale_record())
    except (AssertionError, OSError) as error:
        report["failure"] = str(error)
        desktop.frame().save(output / "failure.png")
        raise
    finally:
        if helper is not None:
            stop_focus_window(helper)
        app.close()


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    if session not in {"gnome", "plasma"} or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("Use the disposable profile from run_linux_desktop_replay.sh.")
    output.mkdir()
    fixture = output / ARCHIVE
    with ZipFile(fixture, "x") as archive:
        for name in ("Documents/", f"Documents/{CHILD}", LOOSE):
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)),
                             b"" if name.endswith("/") else b"ArcForge outline fixture.\n")
    original = fixture.read_bytes()
    with application.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"source": source, "session": session, "binary_sha256": digest,
              "outer_pixels": desktop.size, "status": "failed", "appearance": {"light": {}, "dark": {}}}
    try:
        for appearance, observation in report["appearance"].items():
            check_appearance(application, output / appearance, desktop, accessibility, fixture, appearance, observation)
        backgrounds = {key: sum(value["colors"]["unselected"]["active"][:3])
                       for key, value in report["appearance"].items()}
        assert backgrounds["light"] > backgrounds["dark"], "The two appearance settings rendered the same theme."
        assert fixture.read_bytes() == original
        report["archive_unchanged"] = True
        report["status"] = "passed"
    finally:
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
