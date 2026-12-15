"""Drag-move, modifier-drag-copy, and save a new ZIP folder on Wayland."""

from contextlib import suppress
import json
import os
from pathlib import Path
import sys
import time

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, PARK, pointer_position
from check_wayland_archive_go import editor_values, keys, walk
from check_wayland_open_preview_save import wait
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from verify_internal_archive_edits import create, digest, verify


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    output.mkdir()
    archive = output / "Internal edits.zip"
    saved = output / "Internal edits edited.zip"
    create(archive)
    original = digest(archive)
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source": source, "binary_sha256": digest(application),
              "fixture_sha256": original, "session": session, "outer_pixels": desktop.size, "actions": {}}
    app = None

    def root():
        app.alive()
        return next((node for node in accessibility if node.name == "arcforge"), None)

    def visible(node):
        return node.getState().contains(pyatspi.STATE_SHOWING)

    def rows(name):
        workspace = root()
        if workspace is None:
            return []
        return [node for node in walk(workspace) if node.getRoleName() == "table row" and visible(node)
                and (node.name == name or (node.name or "").startswith(f"{name}, "))]

    def selected(name):
        return any(node.getState().contains(pyatspi.STATE_SELECTED) for node in rows(name))

    def staged(text):
        workspace = root()
        return workspace is not None and any(text in (node.name or "") and visible(node) for node in walk(workspace))

    def edit_has(value):
        workspace = root()
        return workspace is not None and value in editor_values(workspace, focused_only=True)

    def focused(path):
        return next((state for title, state in window_state(app.trace).items()
                     if path.name in title and state.get("keyboard_focus")), None)

    def point(row, *, icon=False):
        bounds = row.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        assert bounds.width > 0 and bounds.height > 4, row.name
        # Empty horizontal space beside a name starts marquee selection.
        inset = 30 if icon else 58
        return (bounds.x + min(inset, bounds.width // 4), bounds.y + bounds.height // 2)

    def screen(point):
        return tuple(value + offset for value, offset in zip(point, origin))

    def move_to(row, *, icon=False):
        target = point(row, icon=icon)
        arrived = pointer_position(desktop, app, surface, screen(target))
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(target, arrived)), (target, arrived)

    def drag(member, folder, copy=False):
        start = wait(f"the visible {member} row", lambda: rows(member))[0]
        target = wait(f"the visible {folder} folder", lambda: rows(folder))[0]
        start_x, start_y = screen(point(start, icon=True))
        target_x, target_y = screen(point(target))
        move_to(start)
        xdotool("click", "1")
        wait(f"the {member} drag source selected", lambda: selected(member))
        move_to(start, icon=True)
        if copy:
            xdotool("keydown", "Control_L")
        try:
            desktop.button(True)
            try:
                # Cross the drag threshold while the pointer is still on the source row.
                time.sleep(0.12)
                desktop.move((start_x + 16, start_y))
                time.sleep(0.12)
                for step in (0.25, 0.5, 0.75, 1):
                    desktop.move((round(start_x + (target_x - start_x) * step),
                                  round(start_y + (target_y - start_y) * step)))
                    time.sleep(0.06)
                frame("copy-target-held" if copy else "move-target-held")
            finally:
                desktop.button(False)
        finally:
            if copy:
                time.sleep(0.12)
                xdotool("keyup", "Control_L")
        desktop.move(PARK)

    def frame(name):
        desktop.frame().save(output / f"{name}.png")

    def save_dialog():
        for program in accessibility:
            if program.name == "arcforge":
                continue
            for node in walk(program):
                if node.name == "Save ZIP As" and node.getRoleName() in {"dialog", "file chooser", "frame"} and visible(node):
                    yield program.name, node

    def save_button():
        for program, dialog in save_dialog():
            for control in walk(dialog):
                if (control.name == "Save" and control.getRoleName() in {"push button", "button"}
                        and visible(control) and control.getState().contains(pyatspi.STATE_SENSITIVE)):
                    return program, control
        return None

    def active_picker():
        if focused(archive) is None:
            return next(save_dialog(), None)
        return None

    def typed_save_target():
        picker = active_picker()
        return picker is not None and str(saved) in editor_values(picker[1], focused_only=True)

    try:
        app = App(application, output / "application", desktop, archive)
        state = wait("the focused workspace and initial archive rows", lambda: (
            focused(archive) and rows("Documents") and rows("Media") and focused(archive)))
        surface = state["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(value - coordinate for value, coordinate in zip(ORIGIN_PROBE, anchor))

        move_to(rows("Documents")[0])
        xdotool("click", "1")
        wait("the Documents folder selected", lambda: selected("Documents"))
        report["stage"] = "new folder"
        keys("ctrl+shift+n")
        wait("the focused default folder name", lambda: edit_has("Untitled Folder"))
        xdotool("type", "--clearmodifiers", "--delay", "25", "Review")
        wait("the typed folder name", lambda: edit_has("Review"))
        keys("Return")
        wait("the staged folder", lambda: rows("Review") and staged("1 pending new folder"))
        desktop.move(PARK)
        frame("01-new-folder")
        assert digest(archive) == original
        report["actions"]["new_folder"] = "Documents/Review/"

        report["stage"] = "move"
        if not rows("Move me.txt"):
            keys("alt+Up")
        drag("Move me.txt", "Documents")
        wait("the moved file selected and the move staged", lambda: (
            selected("Move me.txt") and staged("1 pending rename or move")))
        frame("02-drag-move")
        assert digest(archive) == original
        report["actions"]["pointer_move"] = "Documents/Move me.txt"

        report["stage"] = "copy"
        if not rows("Copy me.txt"):
            keys("alt+Up")
        drag("Copy me.txt", "Media", copy=True)
        wait("the copy selected and staged", lambda: selected("Copy me.txt") and staged("1 pending copy"))
        frame("03-control-drag-copy")
        assert digest(archive) == original
        report["actions"]["control_pointer_copy"] = "Media/Copy me.txt"

        report["stage"] = "save as"
        keys("ctrl+shift+s")
        provider, _ = wait("the focused native Save As chooser", active_picker)
        assert ("kde" if session == "plasma" else "gtk") in provider.casefold(), provider
        keys("alt+n" if session == "plasma" else "ctrl+l", "ctrl+a")
        xdotool("type", "--clearmodifiers", "--delay", "12", str(saved))
        wait("the verified Save As target", typed_save_target)
        report["save_target_verified"] = True
        button_provider, control = wait("the Save button in the chooser", save_button)
        assert button_provider == provider
        frame("04-save-chooser")
        actions = control.queryAction()
        action = next((index for index in range(actions.nActions)
                       if actions.getName(index).casefold() in {"click", "press", "activate"}), None)
        if action is None and session == "plasma" and control.getState().contains(pyatspi.STATE_DEFAULT):
            keys("Return")
        else:
            assert action is not None and actions.doAction(action), provider
        report["save_picker"] = provider
        report["stage"] = "publish the new ZIP"
        wait("the new ZIP at the verified destination", saved.is_file)
        report.update(verify(archive, original, saved))
        report["stage"] = "focus the saved archive"
        wait("the newly saved archive focused", lambda: focused(saved))
        assert focused(saved)["surface"] == surface
        frame("05-saved-copy")
        report["wayland"] = app.scale_record()
        report["status"] = "passed"
        report.pop("stage")
    except Exception:
        with suppress(Exception):
            frame("failure")
        raise
    finally:
        try:
            if app is not None:
                app.close()
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
