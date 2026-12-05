"""Replay recent archives and a three-level File menu on GNOME Wayland."""

import csv
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
from zipfile import ZipFile

from gi.repository import GLib
import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state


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


def click_row(rect):
    x, y, width, height = rect
    click((ORIGIN[0] + x + width // 2, ORIGIN[1] + y + height // 2))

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
        "pane_sizes": {"favorites": 220, "inspector": 360},
    }) + "\n")
    report = {"source": source, "appearance": appearance, "client_points": [WIDTH, HEIGHT],
              "requested_app_zoom": 2.4, "results": {}}
    archives = [output / f"Recent-{index:02}.zip" for index in range(1, 13)]
    for archive in archives:
        shutil.copyfile(fixture, archive)
    original = fixture.read_bytes()

    environment = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(portable), "WAYLAND_DEBUG": "client"}
    environment.pop("DISPLAY")
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    with trace.open("wb") as log:
        process = subprocess.Popen([app, archives[0]], env=environment,
                                   stdout=log, stderr=subprocess.STDOUT)
        try:
            def active(archive):
                title = f"{archive.name} — ArcForge"
                data = window_state(trace).get(title)
                return data if data and data["keyboard_focus"] else None

            root = wait("ArcForge accessible File heading", lambda: next(
                (node for node in desktop
                 if node.get_process_id() == process.pid and visible(node, "File")), None))
            if not active(archives[0]):
                click((720, 130))
            wait("first archive focused", lambda: active(archives[0]))

            def editor(value, focus=False):
                for app_node in desktop:
                    owned = app_node.get_process_id() == process.pid
                    for node in walk(app_node):
                        try:
                            if node.getRoleName() not in ("text", "entry"):
                                continue
                            state = node.getState()
                            if not state.contains(pyatspi.STATE_EDITABLE):
                                continue
                            if focus and not state.contains(pyatspi.STATE_FOCUSED):
                                continue
                            text = node.queryText()
                            if text.getText(0, text.characterCount) == str(value):
                                return ("portable" if owned else "native", node)
                        except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
                            continue
                return None

            report["native_path_fallbacks"] = []
            cycles = int(os.environ.get("ARCFORGE_PROBE_OPEN_PATH_CYCLES", "1"))
            history = archives * cycles
            report["path_requests"] = len(history) - 1
            for previous, following in zip(history, history[1:]):
                key("alt+f")
                field = wait("the Open by path command", lambda: visible(root, "Open by path…"))
                click_row(field)
                route, node = wait("the current path in its editor", lambda: editor(previous))
                if route == "portable":
                    report["native_path_fallbacks"].append(previous.name)
                if not editor(previous, focus=True):
                    if route == "native":
                        click((700, 451))
                    else:
                        click_row(bounds(node))
                wait("focus in the path editor", lambda: editor(previous, focus=True))
                key("ctrl+a")
                subprocess.run(["xdotool", "type", "--clearmodifiers", str(following)],
                               check=True, timeout=8)
                wait("replacement path in its focused editor", lambda: editor(following, focus=True))
                key("Return")
                wait(f"{following.name} focused", lambda: active(following))
            report["recent_seeded"] = len(archives)

            subprocess.run(["xdotool", "key", "--clearmodifiers", "--repeat", "14",
                            "--delay", "115", "ctrl+equal"], check=True, timeout=12)
            wait("compact command overflow", lambda: visible(root, "More commands"))

            try:
                key("alt+f")
                reach(root, "Open recent")
                key("Right")
                wait("first recent archive", lambda: visible(root, archives[-1].name))
                assert not visible(root, archives[0].name), "Recent fits without scroll"
                capture(output, "01-recent-before-scroll")
                target = reach(root, archives[0].name, action="Up", tries=3)
                report["recent_last_row"] = target
                capture(output, "02-recent-last-row")
                key("Return")
                wait("oldest archive focused", lambda: active(archives[0]))
                report["results"]["recent"] = "passed"
            except Exception as error:
                report["results"]["recent"] = str(error)
                capture(output, "00-recent-failure")
                key("Escape")

            try:
                def csv_menu():
                    key("alt+f")
                    locations = {"export_listing": reach(root, "Export listing")}
                    key("Right")
                    locations["full_archive"] = reach(root, "Full archive", tries=5)
                    key("Right")
                    locations["csv"] = reach(root, "CSV…", tries=5)
                    assert visible(root, "Text…"), "The other format is clipped"
                    return locations

                name = "Recent-01 full archive listing.csv"

                def chooser():
                    try:
                        for node in walk(desktop):
                            if node.getRoleName() not in ("text", "entry"):
                                continue
                            state = node.getState()
                            if not all(state.contains(flag) for flag in (
                                    pyatspi.STATE_FOCUSED, pyatspi.STATE_SHOWING, pyatspi.STATE_EDITABLE)):
                                continue
                            edit = node.queryText()
                            if edit.getText(0, edit.characterCount) == name and not active(archives[0]):
                                return name
                    except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
                        return None
                    return None

                result = csv_menu()
                capture(output, "03-export-menu")
                key("Return")
                result["save_dialog"] = wait("focused GTK CSV filename", chooser)
                capture(output, "04-export-save")
                key("Escape")
                wait("archive focus restored after Cancel", lambda: active(archives[0]))
                wait("listing cancellation", lambda: visible(root, "Listing export cancelled."))
                assert not list(output.glob("*.csv"))
                result["cancel_preserved_archive"] = True

                locations = csv_menu()
                click_row(locations["csv"])
                wait("pointer opened the same Save dialog", chooser)
                key("Return")
                destination = output / name
                wait("finished CSV export", lambda: destination.is_file() and active(archives[0]))
                with destination.open(newline="") as stream:
                    rows = list(csv.reader(stream))
                with ZipFile(fixture) as archive:
                    names = archive.namelist()
                assert rows[1][0] == "listing" and rows[1][5] == "archive", rows[1]
                exported = [row[10].rstrip("/") for row in rows[2:] if row[0] == "entry"]
                assert exported == [item.rstrip("/") for item in names], (exported, names)
                result["exported_entries"] = len(exported)
                result["source_order_matches"] = True
                capture(output, "05-export-completed")
                report["results"]["export"] = result
            except Exception as error:
                report["results"]["export"] = str(error)
                capture(output, "00-export-failure")
                key("Escape")

        except Exception as error:
            report["setup_error"] = str(error)
            capture(output, "00-setup-failure")
        finally:
            report["source_archives_unchanged"] = all(archive.read_bytes() == original for archive in archives)
            report["visible_names"] = sorted({node.name for node in walk(desktop) if node.name
                                              and node.getState().contains(pyatspi.STATE_SHOWING)})
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)
    assert report["source_archives_unchanged"], report
    assert report["results"].get("recent") == "passed", report
    assert isinstance(report["results"].get("export"), dict), report


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    run(*map(Path, sys.argv[1:4]), *sys.argv[4:])
