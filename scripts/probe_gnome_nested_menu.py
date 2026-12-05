"""Replay recent archives and a three-level File menu on GNOME Wayland."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_open_path import wait_for_path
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


def bounds(node, fully_visible=True):
    try:
        if not node.getState().contains(pyatspi.STATE_SHOWING):
            return None
        rect = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        if fully_visible and not (
            0 <= rect.x < rect.x + rect.width <= WIDTH
            and 0 <= rect.y < rect.y + rect.height <= HEIGHT
        ):
            return None
        return [rect.x, rect.y, rect.width, rect.height]
    except (NotImplementedError, LookupError, RuntimeError):
        return None


def visible(root, label):
    return next((rect for node in nodes_matching(root, label) if (rect := bounds(node))), None)


def focused(root, label):
    return any(node.getState().contains(pyatspi.STATE_FOCUSED) for node in nodes_matching(root, label))


def move_to(rect, click_row=False):
    x, y, width, height = rect
    point = (ORIGIN[0] + x + width // 2, ORIGIN[1] + y + height // 2)
    if click_row:
        click(point)
    else:
        subprocess.run(["xdotool", "mousemove", *map(str, point)], check=True, timeout=5)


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

            for previous, following in zip(archives, archives[1:]):
                key("alt+f")
                field = wait("the Open by path command", lambda: visible(root, "Open by path…"))
                move_to(field, click_row=True)
                wait_for_path(process, "arcforge-alert-gtk", previous)
                key("ctrl+a")
                subprocess.run(["xdotool", "type", "--clearmodifiers", str(following)],
                               check=True, timeout=8)
                wait_for_path(process, "arcforge-alert-gtk", following)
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
                key("alt+f")
                result = {"export_listing": reach(root, "Export listing")}
                key("Right")
                result["full_archive"] = reach(root, "Full archive", tries=5)
                key("Right")
                result["csv"] = reach(root, "CSV…", tries=5)
                assert visible(root, "Text…"), "The other format is clipped"
                capture(output, "03-export-menu")
                key("Return")

                def chooser():
                    return next((node.name for node in walk(desktop) if node.name
                                 and node.getRoleName() in ("dialog", "frame")
                                 and node.name.startswith("Export Recent-")
                                 and "full archive (CSV)" in node.name), None)

                result["save_dialog"] = wait("native CSV Save dialog", chooser)
                capture(output, "04-export-save")
                key("Escape")
                wait("archive focus restored after Cancel", lambda: (
                    not chooser() and (active(archives[0]) or active(archives[-1]))))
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
            report["no_export_written"] = not list(output.glob("*.csv"))
            report["visible_names"] = sorted({node.name for node in walk(desktop) if node.name
                                              and node.getState().contains(pyatspi.STATE_SHOWING)})
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=8)
    assert report["results"].get("recent") == "passed" and isinstance(report["results"].get("export"), dict), report


if __name__ == "__main__":
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("WAYLAND_DISPLAY") == "arcforge-test"
    run(*map(Path, sys.argv[1:4]), *sys.argv[4:])
