"""Exercise the archive-file Rename command in native Wayland choosers."""

import json
import os
import platform
import subprocess
from zipfile import ZipFile

import pyatspi
from gi.repository import GLib

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, client_origin, rect, showing,
)


ORIGINAL = "Rename Source.zip"
RENAMED = "Renamed Archive.zip"
ENTRY = "KeepMarker.txt"


def focused_filename(dialog, expected):
    for node in walk(dialog):
        try:
            if node.getRoleName() not in ("entry", "text", "combo box"):
                continue
            state = node.getState()
            if not all(state.contains(flag) for flag in (
                pyatspi.STATE_FOCUSED, pyatspi.STATE_SHOWING, pyatspi.STATE_EDITABLE,
            )):
                continue
            value = node.queryText()
            if value.getText(0, value.characterCount) == expected:
                return node
        except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
            continue
    return None



def capture_picker(scene):
    # The focused file-name insertion cursor blinks while the chooser is
    # ready. AT-SPI confirms its focus and value before taking this frame.
    subprocess.run(["import", "-window", "root", str(OUTPUT / f"{scene}.png")],
                   check=True, timeout=8)


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("XDG_SESSION_TYPE") == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    (profile / "settings.json").write_text(json.dumps({
        "appearance": APPEARANCE, "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290},
    }) + "\n")
    source = OUTPUT / ORIGINAL
    destination = OUTPUT / RENAMED
    with ZipFile(source, "x") as archive:
        archive.writestr(ENTRY, b"Original synthetic ZIP for ArcForge's Rename replay.\n")
    original_bytes = source.read_bytes()
    trace = OUTPUT / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source_commit": SOURCE, "desktop": env["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine()}

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, source], env=env, stdout=stream, stderr=subprocess.STDOUT)
    original_title = f"{ORIGINAL} — ArcForge"
    moved_title = f"{RENAMED} — ArcForge"
    try:
        initial = wait("the original archive surface", lambda: window_state(trace).get(original_title))

        def workspace(expected=None):
            return next((name for name, item in window_state(trace).items()
                         if item["surface"] == initial["surface"] and item["keyboard_focus"]
                         and (expected is None or name == expected)), None)

        if not workspace(original_title):
            click((720 * SCALE, 135 * SCALE))
        wait("archive keyboard focus", lambda: workspace(original_title))
        root = wait("archive row", lambda: next((program for program in desktop
                    if showing(program, ENTRY, "table row")), None))
        header = wait("archive Name header", lambda: showing(root, "Name", "column header"))
        unit = rect(header)[3] / 27
        origin = client_origin(trace, initial["surface"])

        def click_control(control):
            x, y, width, height = rect(control)
            assert width > 0 and height > 0
            click((round((origin[0] + (x + width / 2) / unit) * SCALE),
                   round((origin[1] + (y + height / 2) / unit) * SCALE)))

        def file_menu_item(prefix):
            return next((node for node in walk(root) if node.name and node.name.casefold().startswith(prefix)
                         and node.getRoleName() == "menu item" and node.getState().contains(pyatspi.STATE_SHOWING)
                         and node.getState().contains(pyatspi.STATE_ENABLED)), None)

        def chooser():
            if workspace():
                return None
            heading = f"Rename “{ORIGINAL}”"
            for program in desktop:
                if not program.name.startswith(("xdg-desktop-portal-gtk", "xdg-desktop-portal-kde", "arcforge-alert-gtk")):
                    continue
                for role in ("file chooser", "dialog", "frame"):
                    if (dialog := showing(program, heading, role)) and focused_filename(dialog, ORIGINAL):
                        return program.name, dialog
            return None

        def open_rename():
            key("alt+f")
            click_control(wait("File → Rename Archive", lambda: file_menu_item("rename archive")))
            return wait("the owned Rename archive file panel", chooser)

        name, _ = open_rename()
        report["rename_picker"] = name
        capture_picker("01-rename-picker")
        key("Escape")
        wait("the original archive regains keyboard focus", lambda: workspace(original_title))
        assert source.read_bytes() == original_bytes and not destination.exists()
        capture(OUTPUT, "02-canceled-rename")
        report["cancel_preserved_path_and_focus"] = True

        name, dialog = open_rename()
        key("ctrl+a")
        subprocess.run(["xdotool", "type", "--clearmodifiers", RENAMED], check=True, timeout=5)
        wait("the exact new name in the native chooser", lambda: focused_filename(dialog, RENAMED))
        capture_picker("03-new-archive-name")
        key("Return")
        wait("the renamed archive reopens in the same window", lambda:
             destination.is_file() and not source.exists() and workspace(moved_title))
        assert destination.read_bytes() == original_bytes
        wait("the original archive entry is still shown", lambda: showing(root, ENTRY, "table row"))
        capture(OUTPUT, "04-renamed-archive")
        report.update(status="verified", renamed_on_same_surface=True, archive_bytes_unchanged=True)
    except Exception as error:
        report["reason"] = str(error)
        report["windows"] = window_state(trace)
        report["visible_controls"] = [(program.name, node.getRoleName(), node.name)
                                      for program in desktop for node in walk(program)
                                      if node.name and node.getState().contains(pyatspi.STATE_SHOWING)]
        if app.poll() is None:
            capture(OUTPUT, "failure")
        raise
    finally:
        (OUTPUT / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)


if __name__ == "__main__":
    run()
