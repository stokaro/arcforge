"""Replay the non-outline archive views against the current GNOME desktop."""
import csv
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_detached_preview import clipboard
from check_wayland_window_captions import capture, key, wait, window_state
from check_x11_archive_open_scroll import xdotool


ARCHIVE = "ArchiveViews.zip"
FOLDER = "Docs"
VIEWS = (
    ("List", "ctrl+1", "List.txt", "table row"),
    ("Flat List", "ctrl+5", "Flat.txt", "table row"),
    ("Columns", "ctrl+3", "Column.txt", "list item"),
    ("Icons", "ctrl+4", "Icon.txt", "list item"),
)


def contents(name):
    return f"Archive view fixture for {name}.\n".encode()


def drawn_word(output, appearance, expected):
    frame = output / "last-frame.png"
    subprocess.run(["import", "-window", "root", str(frame)], check=True, timeout=6)
    adjust = ["-negate"] if appearance == "dark" else []
    png = subprocess.check_output([
        "convert", str(frame), "-colorspace", "gray", *adjust, "-resize", "150%", "png:-",
    ], timeout=6)
    report = subprocess.run(
        ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=png,
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True, timeout=8,
    )
    for row in csv.DictReader(report.stdout.decode().splitlines(), delimiter="\t"):
        if row["text"].casefold() == expected.casefold():
            return tuple(round((int(row[start]) + int(row[size]) / 2) / 1.5)
                         for start, size in (("left", "width"), ("top", "height")))
    return None


def click(point, twice=False):
    xdotool("mousemove", *map(str, point), "sleep", "0.12", "click", "--repeat",
            "2" if twice else "1", "--delay", "100", "1")


def replay(application, output, source, appearance):
    output.mkdir()
    portable = output / "portable"
    portable.mkdir()
    (portable / "settings.json").write_text(json.dumps({
        "appearance": appearance,
        "window": {"width": 900, "height": 660},
        "pane_sizes": {"favorites": 200, "inspector": 300},
    }) + "\n")
    home = output / "home"
    for folder in ("Desktop", "Documents", "Downloads"):
        (home / folder).mkdir(parents=True)
    fixture = output / ARCHIVE
    with ZipFile(fixture, "x") as archive:
        for _, _, name, _ in VIEWS:
            archive.writestr(ZipInfo(f"{FOLDER}/{name}", (2026, 1, 15, 10, 30, 0)), contents(name))
        archive.writestr(ZipInfo("Top.txt", (2026, 1, 15, 10, 30, 0)), b"Root only.\n")
    original = fixture.read_bytes()
    result = {
        "source": source, "architecture": platform.machine(), "appearance": appearance,
        "requested_window": [900, 660], "archive_sha256": hashlib.sha256(original).hexdigest(),
        "views": {}, "status": "failed",
    }
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable),
           "WAYLAND_DEBUG": "client", "OMP_THREAD_LIMIT": "1"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)

    with trace.open("xb") as log:
        process = subprocess.Popen([application, fixture], env=env, stdout=log, stderr=log)

        def nodes():
            # Ignore GNOME Shell and other applications that might use the same label.
            return (node for app in desktop if app.get_process_id() == process.pid for node in walk(app))

        def node(name, role=None):
            return next((element for element in nodes() if element.name == name
                         and (role is None or element.getRoleName() == role)), None)

        def selected(name, role):
            return any(element.name == name and (role is None or element.getRoleName() == role)
                       and element.getState().contains(pyatspi.STATE_SELECTED) for element in nodes())

        def window(title):
            return next((value for caption, value in window_state(trace).items()
                         if caption == title or (title == ARCHIVE and ARCHIVE in caption)), None)

        def focused(title):
            state = window(title)
            return state if state and state["keyboard_focus"] else None

        def point_for(name):
            return wait(f"the painted name {name}", lambda: drawn_word(output, appearance, name))

        try:
            workspace = wait("initial archive window focus and geometry", lambda: (
                state if (state := focused(ARCHIVE)) and state["window_geometry"] else None
            ))
            width, height = workspace["window_geometry"]
            assert 860 <= width <= 940 and 620 <= height <= 710, workspace
            result["workspace"] = workspace
            wait("the initial Outline folder row", lambda: node(FOLDER, "table row"))

            for label, shortcut, name, role in VIEWS:
                slug = label.lower().replace(" ", "-")
                row_name = f"{FOLDER}/{name}" if label == "List" else name
                preview_title = f"{name} — Preview"
                payload = contents(name)
                key(shortcut)
                wait(f"{label} workspace label", lambda: node(label))
                selection = {"shortcut": shortcut}
                result["views"][label] = selection
                if label in ("Columns", "Icons"):
                    wait(f"{label} shows the folder at the archive root", lambda: node(FOLDER, role))
                    folder_point = point_for(FOLDER)
                    selection["folder_click"] = {"point": folder_point, "double": label == "Icons"}
                    click(folder_point, twice=label == "Icons")
                wait(f"{label} exposes the entry", lambda: node(row_name, role))
                entry_point = point_for(row_name)
                selection["row_label"] = row_name
                selection["painted_row_point"] = entry_point
                if label == "Columns":
                    assert entry_point[0] > folder_point[0], "The child was not drawn to the right of its parent"

                assert not selected(row_name, role), f"{row_name} was selected before its pointer click"
                click(entry_point)
                wait(f"the selected {label} entry", lambda: selected(row_name, role))
                xdotool("mousemove", "5", "150")
                capture(output, f"{slug}-selection")

                subprocess.run(["wl-copy", "--clear"], check=True, timeout=4)
                key("space")
                preview = wait(f"the detached {label} Preview", lambda: focused(preview_title))
                assert preview["surface"] != workspace["surface"]
                wait("the UTF-8 preview tab", lambda: node("Text (UTF-8)"))
                key("ctrl+a")
                key("ctrl+c")
                wait(f"the checked {label} clipboard", lambda: clipboard() == payload)
                selection["clipboard_bytes"] = len(payload)
                key("Escape")
                wait(f"focus restored after {label} Preview", lambda: (
                    focused(ARCHIVE) == workspace and window(preview_title) is None
                ))
                assert selected(row_name, role), "Closing Preview lost the selected entry"
                selection["focus_restored"] = True

                if label == "Columns":
                    key("alt+Up")
                    wait("parent folder navigation removed the child",
                         lambda: node(FOLDER, role) is not None and node(name, role) is None)

            assert fixture.read_bytes() == original
            result["archive_unchanged"] = True
            result["status"] = "passed"
        except Exception as error:
            result["reason"] = str(error)
            result["accessible_nodes"] = [(item.getRoleName(), item.name) for item in nodes()]
            capture(output, "failure")
            raise
        finally:
            (output / "replay.json").write_text(json.dumps(result, indent=2) + "\n")
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=5)


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3], sys.argv[4])
