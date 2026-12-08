"""Exercise Files row actions with the installed Wayland shell integrations."""

from configparser import ConfigParser
import json
import os
import platform
import subprocess
import time
from urllib.parse import unquote
from zipfile import ZipFile

import pyatspi
from gi.repository import GLib

from check_wayland_archive_go import walk
from check_wayland_detached_preview import activate
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, click, client_origin, mouse, pointer_position, rect, showing,
)


ORIGINAL = "Rename Source.zip"
RENAMED = "Renamed Archive.zip"
ENTRY = "KeepMarker.txt"
PINNED = "Replay files"
TARGET = "Files Replay Refresh Target"
SIBLING = "Refreshed.zip"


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
    fixture_root = OUTPUT / "file-probe-fixtures"
    target = fixture_root / TARGET
    target.mkdir(parents=True)
    (profile / "settings.json").write_text(json.dumps({
        "appearance": APPEARANCE, "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 205, "inspector": 275},
        "favorite_places": [{
            "label": PINNED,
            "path": {"encoding": "unix-bytes-hex", "value": os.fsencode(fixture_root).hex()},
        }],
    }) + "\n")
    source = target / ORIGINAL
    destination = target / RENAMED
    sibling = target / SIBLING
    with ZipFile(source, "x") as archive:
        archive.writestr(ENTRY, b"Original synthetic ZIP for ArcForge's Rename replay.\n")
    original_bytes = source.read_bytes()
    trace = OUTPUT / "wayland-client.log"
    shell_data = OUTPUT / "shell-data"
    shell_data.mkdir()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client",
           "XDG_DATA_HOME": str(shell_data)}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source_commit": SOURCE, "desktop": env["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine(),
              "stage": "open workspace"}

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
        header_x, _, _, header_height = rect(header)
        unit = header_height / 27
        origin = client_origin(trace, initial["surface"])

        def move_to_control(bounds):
            x, y, width, height = bounds
            assert width > 0 and height > 0
            point = (round((origin[0] + (x + width / 2) / unit) * SCALE),
                     round((origin[1] + (y + height / 2) / unit) * SCALE))
            expected = tuple(device / SCALE - offset for device, offset in zip(point, origin))
            # The first nested GNOME session can keep its old in-surface
            # pointer position even when the outer X11 position changed.
            mouse("mousemove", 5, 150)
            wait("the pointer leaves the ArcForge client", lambda:
                 pointer_position(trace, initial["surface"]) is None)
            mouse("mousemove", *point)

            def arrived():
                actual = pointer_position(trace, initial["surface"])
                return actual if actual and all(abs(a - b) <= 1 for a, b in zip(actual, expected)) else None

            observed = wait("Wayland pointer confirmation in the target control", arrived)
            report["last_pointer_position"] = {"screen": point, "client": observed}
            return point

        def click_control(control):
            move_to_control(rect(control))
            mouse("mousedown", 1, "sleep", 0.1, "mouseup", 1)

        def files_row(name):
            return next((node for node in walk(root) if node.name == name and node.getRoleName() == "list item"
                         and node.getState().contains(pyatspi.STATE_SHOWING)
                         and 0 <= rect(node)[0] < header_x and rect(node)[2] > 0), None)

        def click_files_row(name, button=1):
            # The initial Downloads scan can insert rows while the pointer is
            # moving. Confirm the named row is still at the captured location.
            def positioned():
                node = files_row(name)
                if not node:
                    return None
                bounds = rect(node)
                point = move_to_control(bounds)
                current = files_row(name)
                if not current or rect(current) != bounds:
                    return None
                report["last_files_target"] = {"name": name, "bounds": bounds, "pointer": point}
                return True

            wait(f"a stable Files row hit target: {name}", positioned)
            mouse("mousedown", button, "sleep", 0.1, "mouseup", button)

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

        def files_action(row_name, menu_command, frame=None):
            click_files_row(row_name, 3)
            wait("the Files row context menu", lambda: file_menu_item("show in file manager"))
            menu_item = wait(f"enabled Files row action: {menu_command}", lambda: file_menu_item(menu_command))
            if frame:
                capture(OUTPUT, frame)
            click_control(menu_item)

        def open_rename():
            files_action(ORIGINAL, "rename archive")
            return wait("the owned Rename archive file panel", chooser)

        report["stage"] = "refresh"
        if not files_row(TARGET):
            pinned = wait("the pinned synthetic Files root", lambda: files_row(PINNED))
            report["initial_root_activation"] = activate(pinned)
        wait("the nested folder", lambda: files_row(TARGET))
        if not files_row(ORIGINAL):
            click_files_row(TARGET)
        wait("the cached archive row", lambda: files_row(ORIGINAL))
        click_files_row(TARGET)
        wait("the collapsed folder hides its archive", lambda: not files_row(ORIGINAL))
        with sibling.open("xb") as new_archive:
            new_archive.write(original_bytes)
        click_files_row(TARGET)
        wait("the old listing after reopening the cached folder", lambda: files_row(ORIGINAL))
        assert not files_row(SIBLING), "The watcher discovered the new sibling before explicit Refresh."
        capture(OUTPUT, "01-cached-files")
        files_action(TARGET, "refresh folder", "02-files-refresh-menu")
        wait("the new sibling after manual Refresh", lambda: files_row(SIBLING))
        assert workspace(original_title) and source.read_bytes() == sibling.read_bytes() == original_bytes
        capture(OUTPUT, "03-refreshed-files")
        report["native_row_refresh_observed_new_archive"] = True

        report["stage"] = "cancel"
        name, _ = open_rename()
        report["rename_picker"] = name
        capture_picker("04-rename-picker")
        key("Escape")
        wait("the original archive regains keyboard focus", lambda: workspace(original_title))
        assert source.read_bytes() == original_bytes and not destination.exists()
        capture(OUTPUT, "05-canceled-rename")
        report["cancel_preserved_path_and_focus"] = True

        report["stage"] = "rename"
        name, dialog = open_rename()
        key("ctrl+a")
        subprocess.run(["xdotool", "type", "--clearmodifiers", RENAMED], check=True, timeout=5)
        wait("the exact new name in the native chooser", lambda: focused_filename(dialog, RENAMED))
        capture_picker("06-new-archive-name")
        key("Return")
        wait("the renamed archive reopens in the same window", lambda:
             destination.is_file() and not source.exists() and workspace(moved_title))
        assert destination.read_bytes() == sibling.read_bytes() == original_bytes
        wait("the original archive entry is still shown", lambda: showing(root, ENTRY, "table row"))
        capture(OUTPUT, "07-renamed-archive")
        report.update(renamed_on_same_surface=True, archive_bytes_unchanged=True)

        report["stage"] = "trash"
        files_action(RENAMED, "move to trash", "08-files-trash-menu")
        wait("the trashed source closes in the same workspace", lambda:
             not destination.exists() and workspace() and not showing(root, ENTRY, "table row"))
        trash = shell_data / "Trash"

        def matching_trash_item():
            for record in (trash / "info").glob("*.trashinfo"):
                config = ConfigParser(interpolation=None)
                config.read(record)
                source_location = unquote(config.get("Trash Info", "Path", fallback=""))
                if source_location == str(destination):
                    item = trash / "files" / record.name.removesuffix(".trashinfo")
                    return item if item.is_file() else None
            return None

        item = wait("the exact original path and relocated ZIP in the isolated Trash", matching_trash_item)
        assert item.read_bytes() == sibling.read_bytes() == original_bytes
        capture(OUTPUT, "09-trashed-archive-closed")
        report["trash_preserved_archive_bytes_after_workspace_closed"] = True

        report["stage"] = "reveal"
        files_action(SIBLING, "show in file manager", "10-files-reveal-menu")

        def selected_in_manager():
            for program in desktop:
                if not any(name in program.name.casefold() for name in ("nautilus", "dolphin")):
                    continue
                for frame in walk(program):
                    if (frame.getRoleName() == "frame" and TARGET in frame.name
                            and frame.getState().contains(pyatspi.STATE_SHOWING)):
                        selected = next((node for node in walk(frame) if node.name == SIBLING
                                         and node.getState().contains(pyatspi.STATE_SELECTED)), None)
                        if selected:
                            capture(OUTPUT, "11-revealed-archive-selected")
                            return {"app": program.name, "name": selected.name, "observation": "AT-SPI"}
                        if "nautilus" in program.name.casefold():
                            # Nautilus shows the selection in its overlay status
                            # even when the icon grid is absent from AT-SPI.
                            capture_picker("11-revealed-archive-selected")
                            pixels = OUTPUT / "11-revealed-archive-selected.png"
                            status = subprocess.run(
                                ["tesseract", str(pixels), "stdout", "--psm", "11"],
                                capture_output=True, check=True, text=True, timeout=8,
                            ).stdout
                            expected = f"{SIBLING} selected ({len(original_bytes)} bytes)"
                            if expected in " ".join(status.translate(str.maketrans("", "", '“”"')).split()):
                                return {"app": program.name, "name": SIBLING, "observation": "visible selection status"}
            return None

        report["file_manager_selection"] = wait("the exact sibling selected in the system file manager",
                                                selected_in_manager)
        assert sibling.read_bytes() == original_bytes
        report.update(status="verified", file_manager_selected_archive=True)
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
