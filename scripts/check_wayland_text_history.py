"""Verify text undo, archive undo, and comment staging on Wayland."""

from contextlib import suppress
import json
import os
from pathlib import Path
import sys

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, PARK, pointer_position
from check_wayland_archive_availability import MENU_ROLES, SHORTCUT
from check_wayland_archive_go import editor_values, keys, walk
from check_wayland_open_preview_save import wait
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from verify_internal_archive_edits import create, digest


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    output.mkdir()
    archive = output / "Archive history.zip"
    create(archive)
    original = digest(archive)
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source": source, "binary_sha256": digest(application),
              "session": session, "fixture_sha256": original, "actions": {}}
    app = None

    def root():
        app.alive()
        return next((node for node in accessibility if node.name == "arcforge"), None)

    def showing():
        workspace = root()
        return (node for node in walk(workspace) if node.getState().contains(pyatspi.STATE_SHOWING)) if workspace else ()

    def row(name):
        return next((node for node in showing() if node.getRoleName() == "table row"
                     and (node.name == name or (node.name or "").startswith(f"{name}, "))), None)

    def status(text):
        return any(text in (node.name or "") for node in showing())

    def editor_value(value):
        workspace = root()
        return workspace is not None and value in editor_values(workspace, focused_only=True)

    def state():
        return next((item for title, item in window_state(app.trace).items()
                     if archive.name in title and item.get("keyboard_focus") and item.get("surface")), None)

    def click_at(point):
        screen = tuple(value + offset for value, offset in zip(point, origin))
        visited = pointer_position(desktop, app, surface, screen)
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, visited)), (point, visited)
        xdotool("click", "1")

    def bounds(node):
        result = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        assert result.width > 0 and result.height > 0, node.name
        return result

    def click(node):
        rect = bounds(node)
        click_at((rect.x + rect.width // 2, rect.y + rect.height // 2))

    def button(name):
        return next((node for node in showing() if node.name == name
                     and node.getRoleName() in {"button", "push button"}), None)

    def edit_action(field, label):
        if field == "rename":
            heading = wait("the Edit menu heading", lambda: next(
                (node for node in showing() if node.name == "Edit" and node.getRoleName() in MENU_ROLES), None))
            click(heading)
        else:
            keys("alt+e")

        def menu_item():
            return next((node for node in showing() if node.getRoleName() in MENU_ROLES
                         and (node.name == label or ((node.name or "").startswith(f"{label} ")
                              and SHORTCUT.fullmatch(node.name[len(label):].replace(" ", ""))))), None)

        item = wait(f"the Edit menu action {label}", menu_item)
        if not item.getState().contains(pyatspi.STATE_ENABLED):
            frame(f"{report['stage'].replace(' ', '-')}-disabled")
            keys("Escape")
            return False
        click(item)
        wait(f"the Edit menu to close after {label}", lambda: menu_item() is None)
        return True

    def enter_text(before, after):
        wait(f"the focused editor containing {before!r}", lambda: editor_value(before))
        keys("ctrl+a")
        xdotool("type", "--clearmodifiers", "--delay", "18", after)
        wait(f"the focused editor containing {after!r}", lambda: editor_value(after))

    def history(label, before, after):
        steps = report["actions"][label] = []
        enter_text(before, after)
        for action, expected in (("shortcut undo", before), ("shortcut redo", after),
                                 ("menu undo", before), ("menu redo", after)):
            report["stage"] = f"{label} {action}"
            chord = "ctrl+z" if action.endswith("undo") else "ctrl+shift+z"
            menu = action.startswith("menu")
            result = {"action": action, "value": expected, "passed": False}
            steps.append(result)
            if menu:
                result["enabled"] = edit_action(label, action.removeprefix("menu ").title())
            else:
                keys(chord)
            if not status("1 pending new folder"):
                raise AssertionError(f"{label} {action} changed archive history")
            try:
                if result.get("enabled") is False:
                    raise AssertionError(f"{action} is disabled")
                wait(f"{label} showing {expected!r} after {action}", lambda: editor_value(expected))
                result["passed"] = True
            except AssertionError as error:
                workspace = root()
                result["actual_focused_values"] = list(editor_values(workspace, focused_only=True)) if workspace else []
                result["error"] = str(error)
                if not menu:
                    raise
                frame(f"{label}-{action.replace(' ', '-')}-failure")
                keys(chord)
                wait(f"keyboard recovery after {label} {action}", lambda: editor_value(expected))
            assert status("1 pending new folder"), f"{label} {action} changed archive history"
            assert digest(archive) == original
        frame(label)

    def frame(name):
        desktop.move(PARK)
        desktop.frame().save(output / f"{name}.png")

    try:
        app = App(application, output / "application", desktop, archive)
        surface = wait("the archive workspace focused", state)["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(value - coordinate for value, coordinate in zip(ORIGIN_PROBE, anchor))
        report["stage"] = "stage a folder"
        click(wait("the Documents row", lambda: row("Documents")))
        wait("Documents selected", lambda: row("Documents").getState().contains(pyatspi.STATE_SELECTED))
        keys("ctrl+shift+n")
        enter_text("Untitled Folder", "Review")
        keys("Return")
        wait("the staged Review folder", lambda: row("Review") and status("1 pending new folder"))

        report["stage"] = "search"
        keys("ctrl+f")
        history("search", "", "Copy")
        report["stage"] = "close search"
        click(wait("the Close search button", lambda: button("Close search")))
        move = wait("the Move me.txt row after closing Search", lambda: row("Move me.txt"))
        report["stage"] = "rename"
        click(move)
        wait("Move me.txt selected", lambda: row("Move me.txt").getState().contains(pyatspi.STATE_SELECTED))
        wait("the selected member's verified text preview", lambda: status("Data verified"))
        assert edit_action("archive list", "Rename…"), "Rename is disabled for this writable entry"
        history("rename", "Move me.txt", "Edited name.txt")
        keys("Escape")
        move = wait("the original name after canceling Rename", lambda: row("Move me.txt"))

        report["stage"] = "comment"
        rect = bounds(move)
        click_at((rect.x + rect.width // 2, rect.y + 3 * rect.height))
        wait("the empty selection and archive inspector", lambda: status("Archive info"))
        comment = wait("the archive comment editor", lambda: next(
            (node for node in showing() if node.getRoleName() in {"entry", "text"}
             and node.getState().contains(pyatspi.STATE_EDITABLE) and node.name == "Comment"), None))
        click(comment)
        history("comment", "", "Delivery note")
        click(wait("the inspector's Save button", lambda: button("Save")))
        wait("the staged archive comment", lambda: status("Comment changed"))
        assert digest(archive) == original
        report["actions"]["comment_staged_source_unchanged"] = True
        frame("comment-staged")

        report["stage"] = "archive undo and redo"
        click(wait("the Move me.txt row", lambda: row("Move me.txt")))
        keys("ctrl+z")
        wait("the comment unstaged with the folder still staged",
             lambda: not status("Comment changed") and status("1 pending new folder"))
        keys("ctrl+shift+z")
        wait("the comment staged again with the folder still staged",
             lambda: status("Comment changed") and status("1 pending new folder"))
        assert digest(archive) == original
        report["actions"]["archive_undo_and_redo"] = True
        frame("archive-redo")
        failed = [f"{name} {step['action']}" for name in ("search", "rename", "comment")
                  for step in report["actions"][name] if not step["passed"]]
        assert not failed, f"Failed text history actions: {', '.join(failed)}"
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
