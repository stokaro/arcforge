"""Replay a grouped archive move and copy through the Wayland clipboard."""

import csv
import json
import os
import platform
import subprocess
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, click, client_origin,
    mouse, pointer_position, rect, showing,
)


ARCHIVE = "Clipboard Review.zip"
SOURCES = ("Amber", "Bravo")
TARGET = "Target"
DESTINATIONS = tuple(f"{TARGET}/{name}" for name in SOURCES)
MOVE_COUNT = "2 pending renames or moves"
COPY_COUNT = "2 pending copies"
REJECTION = "Clipboard changed. Cut or copy archive items to paste them."


def create_fixture(path):
    stamp = (2026, 1, 15, 10, 30, 0)
    with ZipFile(path, "x") as archive:
        for name in (*SOURCES, f"{TARGET}/Keep.txt"):
            archive.writestr(ZipInfo(name, stamp), f"Clipboard fixture for {name}.\n")


def clipboard():
    response = subprocess.run(["wl-paste", "--no-newline", "--type", "text/plain"],
                              text=True, capture_output=True, timeout=4)
    return response.stdout if response.returncode == 0 else None


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("XDG_SESSION_TYPE") == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    (profile / "settings.json").write_text(json.dumps({
        "appearance": APPEARANCE, "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290}, "folders_first": True,
    }) + "\n")
    fixture = OUTPUT / ARCHIVE
    create_fixture(fixture)
    original = fixture.read_bytes()
    trace = OUTPUT / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {"status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine()}

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)

    try:
        initial = wait("archive surface", lambda: window_state(trace).get(title))

        def workbench(dirty=False):
            name = f"*{title}" if dirty else title
            state = window_state(trace).get(name, {})
            return state.get("surface") == initial["surface"] and state.get("keyboard_focus", False)

        if not workbench():
            click((720 * SCALE, 135 * SCALE))
        wait("archive keyboard focus", workbench)
        root = wait("archive accessibility tree", lambda: next(
            (program for program in desktop if showing(program, SOURCES[0], "table row")
             and showing(program, TARGET, "table row")), None))
        header = wait("Name header", lambda: showing(root, "Name", "column header"))
        unit = rect(header)[3] / 27
        origin = client_origin(trace, initial["surface"])

        def row(name):
            return next((node for node in walk(root) if node.name
                         and node.getRoleName() == "table row"
                         and node.getState().contains(pyatspi.STATE_SHOWING)
                         and node.name.split(", ", 1)[0] == name), None)

        def selected(name):
            control = row(name)
            return control and control.getState().contains(pyatspi.STATE_SELECTED)

        def click_control(control):
            x, y, width, height = rect(control)
            assert width > 0 and height > 0, control.name
            point = (round((origin[0] + (x + width / 2) / unit) * SCALE),
                     round((origin[1] + (y + height / 2) / unit) * SCALE))
            report["pointer_target"] = {"name": control.name, "screen": point}
            # Nested Mutter can miss an outer XTEST motion while it owns the pointer.
            mouse("mousemove", 5, 150, "sleep", 0.2, "mousemove", *point)

            def pointer_here():
                position = pointer_position(trace, initial["surface"])
                if position is None:
                    return False
                observed = tuple(round((offset + value) * SCALE) for offset, value in zip(origin, position))
                return all(abs(left - right) <= 3 for left, right in zip(point, observed))

            wait(f"pointer delivered to {control.name}", pointer_here)
            click(point)

        def prepare_group(action, shortcut):
            click_control(wait("the first source row", lambda: row(SOURCES[0])))
            wait("only the first source is selected", lambda: selected(SOURCES[0]) and not selected(SOURCES[1]))
            # Keep Shift down across the frame that handles the arrow key.
            mouse("keydown", "Shift_L", "sleep", 0.1, "key", "Down", "sleep", 0.15, "keyup", "Shift_L")
            wait("both sources selected", lambda: all(selected(name) for name in SOURCES))
            key(shortcut)
            wait(f"{action} two items", lambda: any(
                node.name and node.name.startswith(f"{action} 2 items.") for node in walk(root)))
            text = wait("the two archive paths on the system clipboard", matching_clipboard)
            assert fixture.read_bytes() == original and workbench()
            return text

        def matching_clipboard():
            text = clipboard()
            return text if text and sorted(text.splitlines()) == sorted(SOURCES) else None

        def search_edit(focused=True):
            return next((node for node in walk(root)
                         if node.getRoleName() in ("entry", "text")
                         and "placeholder-text:Search archive" in node.getAttributes()
                         and node.getState().contains(pyatspi.STATE_SHOWING)
                         and (not focused or (node.getState().contains(pyatspi.STATE_FOCUSED)
                                              and node.getState().contains(pyatspi.STATE_EDITABLE)))), None)

        def displayed_search(expected):
            frame = OUTPUT / "00-search-received-paste.png"
            subprocess.run(["import", "-window", "root", str(frame)], check=True, timeout=8)
            recognition = subprocess.check_output(
                ["tesseract", str(frame), "stdout", "--psm", "11", "tsv"],
                text=True, stderr=subprocess.DEVNULL, timeout=8)
            words = [item for item in csv.DictReader(recognition.splitlines(), delimiter="\t")
                     if item["text"] and item["text"].strip()]
            for close in (item for item in words if item["text"] == "Close"):
                left, top = int(close["left"]), int(close["top"])
                if not any(item["text"] == "search" and abs(int(item["top"]) - top) <= 5 * SCALE
                           and left < int(item["left"]) < left + 75 * SCALE for item in words):
                    continue
                region = (f"{375 * SCALE}x{26 * SCALE}"
                          f"+{left - 385 * SCALE}+{top - 8 * SCALE}")
                cropped = subprocess.check_output(
                    ["convert", str(frame), "-crop", region, "+repage", "-resize", "300%", "png:-"],
                    timeout=6)
                text = subprocess.check_output(
                    ["tesseract", "stdin", "stdout", "--psm", "7"], input=cropped,
                    stderr=subprocess.DEVNULL, timeout=6).decode()
                observed = " ".join(text.split())
                report["observed_search_text"] = observed
                if observed.strip("[]| ") == expected:
                    return True
            return False

        def select_destination():
            click_control(wait("destination folder row", lambda: row(TARGET)))
            wait("only the destination is selected", lambda:
                 selected(TARGET) and not any(selected(name) for name in SOURCES))

        cut_text = prepare_group("Cut", "ctrl+x")
        key("ctrl+f")
        wait("editable archive search focus", search_edit)
        key("ctrl+v")
        expected_search = " ".join(cut_text.splitlines())
        wait("both rendered paths in the archive search", lambda:
             showing(root, "0 visible rows · 3 archive entries · Search active")
             and displayed_search(expected_search))
        assert workbench() and not showing(root, MOVE_COUNT)
        close_search = wait("enabled Close search action", lambda: next(
            (node for node in walk(root) if node.name == "Close search"
             and node.getState().contains(pyatspi.STATE_SHOWING)
             and node.getState().contains(pyatspi.STATE_ENABLED)), None))
        click_control(close_search)
        wait("the archive rows return after closing search", lambda: all(row(name) for name in SOURCES))
        report["paste_respected_text_focus"] = True

        select_destination()
        marker = "A different clipboard owner"
        subprocess.run(["wl-copy", "--type", "text/plain"], input=marker, text=True, check=True, timeout=5)
        wait("the external clipboard owner and payload", lambda: clipboard() == marker)
        wait("archive and destination retain focus before Paste", lambda: workbench() and selected(TARGET))
        key("ctrl+v")
        wait("clipboard replacement refused with visible status", lambda: showing(root, REJECTION))
        assert workbench() and fixture.read_bytes() == original and selected(TARGET)
        assert not showing(root, MOVE_COUNT)
        capture(OUTPUT, "01-stale-clipboard-refused")
        report["stale_paste_refused"] = True

        report["cut_paths"] = prepare_group("Cut", "ctrl+x").splitlines()
        select_destination()
        key("alt+e")
        paste = wait("enabled Paste in the Edit menu", lambda: next(
            (node for node in walk(root) if node.name and node.name.casefold() in ("paste", "paste ctrl+v")
             and node.getRoleName() == "menu item" and node.getState().contains(pyatspi.STATE_SHOWING)
             and node.getState().contains(pyatspi.STATE_ENABLED)), None))
        click_control(paste)
        wait("two staged moves", lambda: workbench(dirty=True) and showing(root, MOVE_COUNT))
        key("ctrl+1")
        wait("the two full moved paths", lambda: all(row(name) for name in DESTINATIONS))
        assert not any(row(name) for name in SOURCES)
        capture(OUTPUT, "02-group-moved")
        key("ctrl+z")
        wait("one Undo returns both original paths", lambda: workbench() and all(row(name) for name in SOURCES))
        assert not any(row(name) for name in DESTINATIONS)
        key("ctrl+shift+z")
        wait("one Redo returns both moved paths", lambda:
             workbench(dirty=True) and all(row(name) for name in DESTINATIONS)
             and not any(row(name) for name in SOURCES) and showing(root, MOVE_COUNT))
        key("ctrl+z")
        wait("clean archive before copy", workbench)
        key("ctrl+2")
        wait("the Outline destination row after undo", lambda: row(TARGET) and all(row(name) for name in SOURCES))
        report["group_move_undo_redo"] = True

        report["copy_paths"] = prepare_group("Copied", "ctrl+c").splitlines()
        select_destination()
        key("ctrl+v")
        wait("two staged copies", lambda: workbench(dirty=True) and showing(root, COPY_COUNT))
        key("ctrl+1")
        wait("the two original paths and the two copies", lambda:
             all(row(name) for name in (*SOURCES, *DESTINATIONS)))
        capture(OUTPUT, "03-group-copied")
        key("ctrl+z")
        wait("one Undo removes both copies", lambda: workbench()
             and all(row(name) for name in SOURCES) and not any(row(name) for name in DESTINATIONS))
        key("ctrl+shift+z")
        wait("one Redo returns both copies", lambda: workbench(dirty=True) and showing(root, COPY_COUNT)
             and all(row(name) for name in (*SOURCES, *DESTINATIONS)))
        key("ctrl+z")
        wait("clean workspace after the second Undo", workbench)
        assert fixture.read_bytes() == original
        report.update(status="verified", group_copy_undo_redo=True, source_unchanged=True)
    except Exception as error:
        report["failure"] = str(error)
        report["window_state"] = window_state(trace)
        report["accessible_nodes"] = [
            (program.name, node.getRoleName(), node.name,
             node.getState().contains(pyatspi.STATE_SHOWING),
             node.getState().contains(pyatspi.STATE_FOCUSED),
             node.getState().contains(pyatspi.STATE_SELECTED))
            for program in desktop for node in walk(program) if node.name
        ]
        if app.poll() is None:
            subprocess.run(["import", "-window", "root", str(OUTPUT / "failure.png")], check=False, timeout=8)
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
