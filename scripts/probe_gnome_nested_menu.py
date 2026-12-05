"""Replay current-view and selection listing exports on native Wayland desktops."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

from gi.repository import GLib
import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from scoped_listing_fixture import DISTRACTOR, NAMES, QUERY, SELECTED, verify


WIDTH, HEIGHT = 900, 660
ORIGIN = (269, 124)


def nodes_matching(root, label):
    for node in walk(root):
        try:
            if node.name == label or node.name.startswith(label + " Ctrl+"):
                yield node
        except (AttributeError, LookupError, RuntimeError):
            continue


def bounds(node):
    try:
        if not node.getState().contains(pyatspi.STATE_SHOWING):
            return None
        rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        if not (0 <= rect.x < rect.x + rect.width <= WIDTH
                and 0 <= rect.y < rect.y + rect.height <= HEIGHT):
            return None
        return [rect.x, rect.y, rect.width, rect.height]
    except (NotImplementedError, LookupError, RuntimeError):
        return None

def visible(root, label):
    return next((rect for node in nodes_matching(root, label) if (rect := bounds(node))), None)


def focused(root, label):
    return any(node.getState().contains(pyatspi.STATE_FOCUSED) for node in nodes_matching(root, label))


def click_row(rect, origin):
    x, y, width, height = rect
    click((origin[0] + x + width // 2, origin[1] + y + height // 2))

def reach(root, label, action="Down", tries=28):
    for _ in range(tries):
        if focused(root, label):
            return wait(f"{label} visible with keyboard focus", lambda: visible(root, label))
        key(action)
        time.sleep(0.10)
    raise AssertionError(f"Keyboard did not reach {label!r}")


def run(app, fixture, output, source, appearance):
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": WIDTH, "height": HEIGHT},
        "pane_sizes": {"favorites": 220, "inspector": 290},
    }) + "\n")
    report = {"status": "failed", "source": source, "appearance": appearance,
              "client_points": [WIDTH, HEIGHT], "steps": {}}
    archive = output / "Scoped.zip"
    shutil.copyfile(fixture, archive)
    original = fixture.read_bytes()
    environment = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    environment.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    portal_pid = int(os.environ.get("ARCFORGE_KDE_CHOOSER_PID", "0"))
    desktop = pyatspi.Registry.getDesktop(0)
    client_origin = None
    with trace.open("wb") as log:
        process = subprocess.Popen([app, archive], env=environment,
                                   stdout=log, stderr=subprocess.STDOUT)
        try:
            def active():
                data = window_state(trace).get("Scoped.zip — ArcForge")
                return data if data and data["keyboard_focus"] else None

            report["stage"] = "load the synthetic ZIP"
            root = wait("ArcForge accessible File and outline rows", lambda: next(
                (node for node in desktop
                 if node.get_process_id() == process.pid and visible(node, DISTRACTOR)), None))
            if not active():
                click((720, 140))
            window = wait("archive receives keyboard focus", active)
            client_origin = ORIGIN
            if os.environ.get("XDG_CURRENT_DESKTOP") == "KDE":
                from window_origin import origin

                client_origin = origin(trace, window["surface"])
            report["client_origin"] = client_origin
            report["decoration_mode"] = window["decoration_mode"]

            def open_scopes():
                key("alt+f")
                reach(root, "Export listing")
                key("Right")
                wait("Current view and Selection options",
                     lambda: visible(root, "Current view") and visible(root, "Selection"))

            def open_format(scope, format_name):
                open_scopes()
                reach(root, scope, tries=5)
                key("Right")
                wait("both formats in the submenu",
                     lambda: visible(root, "Text…") and visible(root, "CSV…"))
                return reach(root, format_name + "…", tries=5)

            def chooser(expected):
                if active():
                    return None
                for other in desktop:
                    owner = other.get_process_id()
                    if owner == process.pid or (portal_pid and owner != portal_pid):
                        continue
                    for node in walk(other):
                        try:
                            if node.getRoleName() not in ("text", "entry"):
                                continue
                            state = node.getState()
                            if not all(state.contains(flag) for flag in (
                                    pyatspi.STATE_FOCUSED, pyatspi.STATE_SHOWING, pyatspi.STATE_EDITABLE)):
                                continue
                            edit = node.queryText()
                            if edit.getText(0, edit.characterCount) == expected:
                                return other.name or node.name
                        except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
                            continue
                return None

            def export_case(scope, format_name, scene=None):
                report["stage"] = f"{scope} {format_name}"
                extension = {"Text": "txt", "CSV": "csv"}[format_name]
                filename = f"Scoped {scope.lower()} listing.{extension}"
                destination = output / filename
                rect = open_format(scope, format_name)
                if scene:
                    capture(output, f"{scene}-menu")
                key("Return")
                route = wait("focused system Save filename", lambda: chooser(filename))
                if scene:
                    capture(output, f"{scene}-picker")
                    key("Escape")
                    wait("archive focus restored on cancellation", active)
                    assert not destination.exists()
                    wait("cancellation returns workspace to the ready state",
                         lambda: any(node.name == "Listing export cancelled." for node in walk(root)))
                    rect = open_format(scope, format_name)
                    click_row(rect, client_origin)
                    assert wait("pointer opened the same Save dialog", lambda: chooser(filename)) == route
                key("Return")
                wait("published listing and archive focus", lambda: destination.is_file() and active())
                report["steps"][f"{scope} {format_name}"] = {
                    "chooser_application": route, "expected_kde_backend_pid": portal_pid or None,
                    "file": filename, "canceled_first": bool(scene),
                }

            report["stage"] = "filter to the three Guide files"
            key("ctrl+f")
            subprocess.run(["xdotool", "type", "--clearmodifiers", QUERY], check=True, timeout=5)
            wait("three Guide rows and no distractor",
                 lambda: all(visible(root, name) for name in NAMES if name != DISTRACTOR)
                 and not visible(root, DISTRACTOR))
            report["stage"] = "Selection disabled without selection"
            open_scopes()
            choices = list(nodes_matching(root, "Selection"))
            assert choices and not any(node.getState().contains(pyatspi.STATE_ENABLED) for node in choices)
            key("Escape")
            if visible(root, "Open recent"):
                key("Escape")
            report["steps"]["selection_disabled_without_selection"] = True

            export_case("Current view", "Text", "01-current-view")
            export_case("Current view", "CSV")

            report["stage"] = "select the Japanese filename"
            click_row(wait("visible Japanese file row", lambda: visible(root, SELECTED)), client_origin)
            wait("one selected archive row", lambda: any(
                node.name and node.name.startswith("1 selected") for node in walk(root)))
            export_case("Selection", "CSV", "02-selection")
            export_case("Selection", "Text")
            capture(output, "03-selection-complete")

            report["original_archive_unchanged"] = archive.read_bytes() == original
            assert report["original_archive_unchanged"]
            report["status"] = "passed"
        except Exception as error:
            report["error"] = str(error)
            capture(output, "00-failure")
            raise
        finally:
            report["visible_names"] = sorted({node.name for node in walk(desktop) if node.name
                                              and node.getState().contains(pyatspi.STATE_SHOWING)})
            (output / "replay.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
            if process.poll() is None:
                try:
                    process.terminate()
                except PermissionError:
                    if client_origin is None or not active():
                        raise
                    click((client_origin[0] + WIDTH - 15, client_origin[1] - 14))
                process.wait(timeout=8)
    verify(fixture, output)


if __name__ == "__main__":
    assert os.environ.get("WAYLAND_DISPLAY") in ("arcforge-test", "arcforge-plasma")
    app, fixture, output, source, appearance = sys.argv[1:]
    run(Path(app), Path(fixture), Path(output), source, appearance)
