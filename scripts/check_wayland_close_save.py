"""Approve and cancel a guarded Save requested by Close Archive on Wayland."""

import argparse
import csv
import json
import os
import platform
import struct
import subprocess
from pathlib import Path
from zipfile import ZipFile, ZipInfo
import zlib

import pyatspi

from check_wayland_archive_go import editor_values, find, snapshot
from check_wayland_archive_close import Observation, active_helper, click, keys
from check_wayland_window_captions import wait, window_state

OLD = b"Guide.txt"
NEW = "Revised.txt"
KEEP = "KeepMarker.txt"
GUIDE = b"The original synthetic guide.\n"
MARKER = b"Unchanged second entry.\n"
COMMENT = b"Original synthetic archive comment"


def extra_tags(data):
    tags = []
    offset = 0
    while offset + 4 <= len(data):
        tag, count = struct.unpack_from("<HH", data, offset)
        tags.append(tag)
        offset += 4 + count
    assert offset == len(data), "Malformed extra field"
    return tags


def archive_output(path):
    with ZipFile(path) as archive:
        assert archive.namelist() == [NEW, KEEP], archive.namelist()
        assert archive.testzip() is None
        assert archive.read(NEW) == GUIDE and archive.read(KEEP) == MARKER
        assert archive.comment == COMMENT
        entry = archive.getinfo(NEW)
        assert 0x7075 not in extra_tags(entry.extra)
        payload = path.read_bytes()
        name_size, extra_size = struct.unpack_from("<HH", payload, entry.header_offset + 26)
        extra_offset = entry.header_offset + 30 + name_size
        assert 0x7075 not in extra_tags(payload[extra_offset:extra_offset + extra_size])


def save_button(screen, lines, guarded=False):
    """Recognize the highlighted Save independently of the rest of the window."""
    cancel_x = None
    if guarded:
        left, top, width, height, page_mode = 475, 541, 490, 60, "11"
    else:
        cancel_x, cancel_y = screen.label("cancel", lines, (290, 225, 1250, 800))
        left, top, width, height, page_mode = 490, cancel_y - 11, 470, 22, "7"
    for threshold in (45, 63, 32, 81):
        strip = subprocess.check_output([
            "convert", str(screen.image), "-crop", f"{width}x{height}+{left}+{top}", "+repage",
            "-colorspace", "gray", "-auto-level", "-scale", "300%",
            "-threshold", f"{threshold}%", "png:-",
        ], timeout=5)
        words = subprocess.run(
            ["tesseract", "stdin", "stdout", "--psm", page_mode, "tsv"], input=strip,
            capture_output=True, check=True, timeout=5,
        ).stdout.decode()
        tokens = [row for row in csv.DictReader(words.splitlines(), delimiter="\t")
                  if any(character.isalpha() for character in row["text"])]
        labels = [row["text"].strip("|— ").casefold().replace("’", "'") for row in tokens]
        if "cancel" not in labels:
            continue
        matches = [row for index, row in enumerate(tokens)
                   if labels[index] == "save" and (index == 0 or labels[index - 1] != "don't")]
        points = [
            (left + (int(row["left"]) + int(row["width"]) // 2) // 3,
             top + (int(row["top"]) + int(row["height"]) // 2) // 3)
            for row in matches
        ]
        if cancel_x is not None:
            # In the three-button prompt, Save is across from Cancel. Avoid
            # clicking Don't Save if OCR misreads the preceding word.
            points = [point for point in points if abs(point[0] - cancel_x) >= 145]
        if len(points) == 1:
            return points[0]
    raise AssertionError("Expected one Save button on the alert's action row")


def run(options):
    os.environ.setdefault("OMP_THREAD_LIMIT", "1")
    output = options.output.resolve()
    settings = output / "portable"
    settings.mkdir(parents=True)
    (settings / "settings.json").write_text(json.dumps({
        "appearance": options.appearance, "window": {"width": 1140, "height": 740},
        "pane_sizes": {"favorites": 180, "inspector": 300},
    }) + "\n")
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    fixture = home / "Documents" / "Close Save.zip"
    guide = ZipInfo(OLD.decode(), (2026, 1, 15, 10, 30, 0))
    guide.extra = struct.pack("<HHBI", 0x7075, len(OLD) + 5, 1, zlib.crc32(OLD)) + OLD
    with ZipFile(fixture, "x") as archive:
        archive.writestr(guide, GUIDE)
        archive.writestr(ZipInfo(KEEP, guide.date_time), MARKER)
        archive.comment = COMMENT
    original = fixture.read_bytes()
    report = {
        "status": "failed", "source_commit": options.source, "platform": platform.platform(),
        "desktop": os.environ["XDG_CURRENT_DESKTOP"], "appearance": options.appearance,
        "alert_helper": options.helper, "input": "XTEST to the nested compositor", "frames": [],
    }
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(settings), "WAYLAND_DEBUG": "client"}
    del env["DISPLAY"]
    trace = output / "wayland-client.log"
    with trace.open("wb") as stream:
        app = subprocess.Popen([options.application, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)
        screen = Observation(app, output, report)
        desktop = pyatspi.Registry.getDesktop(0)
        original_name = OLD.decode()
        renamed_row = f"{NEW}, Renamed from {original_name}"
        close_prompt = ("save the changes", "don't save", "cancel")
        guard_prompt = ("save these archive changes", "0x7075")

        def archive_tree():
            return next((application for application in desktop if find(application, KEEP, "table row")), None)

        def table_row(name):
            tree = archive_tree()
            return find(tree, name, "table row") if tree else None

        def focused_editor_has(value):
            tree = archive_tree()
            return tree and value in list(editor_values(tree, focused_only=True))

        def workspace_focus():
            return any(fixture.name in title and state["keyboard_focus"]
                       for title, state in window_state(trace).items())

        def capture(name):
            snapshot(output / f"{name}.png")
            report["frames"].append(name)

        try:
            report["last_stage"] = "initial archive"
            wait("both initial archive rows", lambda: table_row(original_name) and table_row(KEEP))
            if report["desktop"] == "GNOME" and not workspace_focus():
                # Shell may start in Activities. Click the ArcForge thumbnail,
                # or the same empty archive-list area if the overview just closed.
                click((545, 340))
            wait("the focused archive", workspace_focus)
            keys("Down")
            wait("the selected Guide.txt row", lambda: table_row(original_name).getState().contains(pyatspi.STATE_SELECTED))
            report["last_stage"] = "focus the inline rename editor"
            keys("F2")
            wait("the focused Guide.txt filename editor", lambda: focused_editor_has(original_name))
            keys("ctrl+a")
            subprocess.run(["xdotool", "type", "--clearmodifiers", "--delay", "25", NEW], check=True, timeout=5)
            report["last_stage"] = "confirm the typed name in the inline editor"
            wait("the entered filename in the focused editor", lambda: focused_editor_has(NEW))
            keys("Return")
            wait("the staged renamed row", lambda: table_row(renamed_row) and not table_row(original_name))
            capture("01-staged-rename")
            assert fixture.read_bytes() == original

            def open_review(first_name, second_name):
                keys("ctrl+w")
                first = screen.wait(first_name, close_prompt, capture=True)
                assert active_helper(app, options.helper), "Unexpected close prompt provider"
                if report["desktop"] == "GNOME":
                    # Libadwaita marks Save as the default response. Press
                    # Return while the real close alert has keyboard focus.
                    keys("Return")
                else:
                    click(save_button(screen, first))
                second = screen.wait(second_name, guard_prompt, capture=True, region="600x440+420+215")
                assert active_helper(app, options.helper), "Unexpected guarded Save provider"
                assert fixture.read_bytes() == original, "Before approval the source must be byte-identical"
                return second

            open_review("02-native-close-prompt", "03-guarded-save")
            keys("Escape")
            report["last_stage"] = "dismiss the guarded Save review"
            wait("the guarded Save helper to exit", lambda: not active_helper(app, options.helper))
            wait("focus back in the original archive", workspace_focus)
            wait("the staged rename survived", lambda: table_row(renamed_row) and not table_row(original_name))
            capture("04-canceled-save-kept-draft")
            assert not active_helper(app, options.helper) and fixture.read_bytes() == original
            report["cancel_kept_staged_rename_and_source"] = True
            report["cancel_restored_archive_focus"] = True

            approval = open_review("05-retried-close-prompt", "06-retried-save-review")
            click(save_button(screen, approval, guarded=True))
            report["last_stage"] = "07-saved-and-closed"
            wait("focus in the empty ArcForge workspace", lambda: any(
                title == "ArcForge" and state["keyboard_focus"] for title, state in window_state(trace).items()
            ))
            wait("the archive rows to disappear", lambda: not archive_tree())
            assert not active_helper(app, options.helper) and fixture.read_bytes() != original
            archive_output(fixture)
            capture("07-saved-and-closed")
            report["save_published_and_closed_archive"] = True
            report["retained_payloads_crc_and_comment_verified"] = True
            report["renamed_entry_unicode_path_removed_from_both_headers"] = True
            report["status"] = "passed"
        except Exception as error:
            report["reason"] = str(error)
            snapshot(output / "failure.png")
            raise
        finally:
            if report["status"] == "passed":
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
    parser.add_argument("--appearance", choices=("light", "dark"), required=True)
    parser.add_argument("--helper", required=True)
    if os.environ.get("XDG_SESSION_TYPE") != "wayland" or not all(os.environ.get(key) for key in ("DISPLAY", "WAYLAND_DISPLAY")):
        parser.error("Use an isolated Wayland desktop nested in X11")
    run(parser.parse_args())
