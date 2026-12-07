"""Replay the non-outline archive views on the current Wayland desktop."""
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

from check_wayland_archive_go import click, walk
from check_wayland_detached_preview import clipboard
from check_wayland_window_captions import capture, key, wait, window_state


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
    # Limit recognition to the archive contents on the fixed nested desktop.
    # This leaves out the Inspector, path bar, and files sidebar.
    left, top = 470, 233
    for threshold in (60, 65, 75, 55, 72):
        png = subprocess.check_output([
            "convert", str(frame), "-crop", f"394x476+{left}+{top}", "+repage",
            "-colorspace", "gray", *adjust, "-resize", "200%", "-threshold", f"{threshold}%", "png:-",
        ], timeout=6)
        report = subprocess.run(
            ["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=png,
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, check=True, timeout=8,
        )
        matches = [row for row in csv.DictReader(report.stdout.decode().splitlines(), delimiter="\t")
                   if row["text"].casefold() == expected.casefold()]
        if len(matches) == 1:
            row = matches[0]
            return (left + round((int(row["left"]) + int(row["width"]) / 2) / 2),
                    top + round((int(row["top"]) + int(row["height"]) / 2) / 2))
    return None


def pointer_click(point, twice=False):
    click(point, clicks=2 if twice else 1)
    click((5, 150), clicks=0)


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
        "desktop": os.environ["XDG_CURRENT_DESKTOP"],
        "requested_window": [900, 660], "archive_sha256": hashlib.sha256(original).hexdigest(),
        "views": {}, "status": "failed",
    }
    env = {**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(portable),
           "WAYLAND_DEBUG": "client", "OMP_THREAD_LIMIT": "1"}
    env.pop("DISPLAY", None)
    trace = output / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    # wl-copy can briefly take keyboard focus on GNOME. Clear it before
    # ArcForge starts, then require a new, distinct payload for each view.
    subprocess.run(["wl-copy", "--clear"], check=True, timeout=4)
    wait("cleared system clipboard", lambda: clipboard() is None)
    last_copied = None
    click((5, 150), clicks=0)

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

        def verify_icon_input(point, description, outcome, twice=False):
            pointer_click(point, twice=twice)
            try:
                wait(f"{description} from the name", outcome)
                return "name"
            except AssertionError:
                capture(output, f"{description}-name-failure")
                # The icon is immediately above its name. Test it separately
                # so a working icon cannot mask a broken name hit target.
                pointer_click((point[0], point[1] - 35), twice=twice)
                wait(f"{description} from the icon", outcome)
                return "icon-only"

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
                    if label == "Icons":
                        selection["folder_input"] = verify_icon_input(
                            folder_point, "open-folder", lambda: node(row_name, role), twice=True,
                        )
                    else:
                        parent_before = point_for("Top.txt")
                        pointer_click(folder_point)
                wait(f"{label} exposes the entry", lambda: node(row_name, role))
                entry_point = point_for(row_name)
                selection["row_label"] = row_name
                selection["painted_row_point"] = entry_point
                if label == "Columns":
                    assert entry_point[0] > folder_point[0], "The child was not drawn to the right of its parent"
                    parent_after = point_for("Top.txt")
                    selection["parent_row_before"] = parent_before
                    selection["parent_row_after"] = parent_after
                    assert abs(parent_after[0] - parent_before[0]) <= 2, (
                        f"Opening the child shifted the parent row: {parent_before} -> {parent_after}"
                    )

                assert not selected(row_name, role), f"{row_name} was selected before its pointer click"
                if label == "Icons":
                    selection["file_input"] = verify_icon_input(
                        entry_point, "select-file", lambda: selected(row_name, role),
                    )
                else:
                    pointer_click(entry_point)
                wait(f"the selected {label} entry", lambda: selected(row_name, role))
                capture(output, f"{slug}-selection")

                key("space")
                preview = wait(f"the detached {label} Preview", lambda: focused(preview_title))
                assert preview["surface"] != workspace["surface"]
                wait("the UTF-8 preview tab", lambda: node("Text (UTF-8)"))
                key("ctrl+a")
                capture(output, f"{slug}-preview-selection")
                assert focused(preview_title), "Preview lost focus before copying its selection"
                key("ctrl+c")
                observed = wait(f"the changed {label} clipboard", lambda: (
                    value if (value := clipboard()) != last_copied else None
                ))
                selection["clipboard_bytes"] = len(observed)
                selection["clipboard_sha256"] = hashlib.sha256(observed).hexdigest()
                assert observed == payload, f"{label} copied different bytes"
                last_copied = observed
                wait("focus on the detached preview before Escape", lambda: focused(preview_title))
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
            icons = result["views"]["Icons"]
            assert icons["folder_input"] == icons["file_input"] == "name", icons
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
