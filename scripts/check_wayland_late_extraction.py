"""Cancel an extraction copying its last member on a real Wayland desktop."""

from contextlib import suppress
import json
import os
from pathlib import Path
import sys

import pyatspi

from check_linux_archive_selection import ORIGIN_PROBE, pointer_position
from check_wayland_archive_go import keys, walk
from check_wayland_open_preview_save import wait
from check_wayland_pane_replay import App, Desktop, ocr
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from verify_late_extraction import ARCHIVE_NAME, NAMES, create, digest, late_sample, verify


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    output.mkdir()
    archive = output / ARCHIVE_NAME
    target = output / f"{archive.stem}-extracted"
    manifest = create(archive)
    os.environ["ARCFORGE_CAPTURE_LATE_EXTRACTION"] = str(archive)
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {"status": "failed", "source": source, "desktop": session, "app_sha256": digest(application),
              "fixture": manifest, "stage": "open archive"}
    app = None

    def elements(root):
        return (node for node in walk(root) if node.getState().contains(pyatspi.STATE_SHOWING))

    def workspace_nodes():
        app.alive()
        workspace = next((node for node in accessibility if node.name == "arcforge"), None)
        return elements(workspace) if workspace is not None else ()

    def workspace():
        return next((state for title, state in window_state(app.trace).items()
                     if ARCHIVE_NAME in title and state.get("keyboard_focus") and state.get("surface")), None)

    def control(labels, roles):
        return next((node for node in workspace_nodes()
                     if node.name in labels and node.getRoleName() in roles
                     and node.getState().contains(pyatspi.STATE_SENSITIVE)), None)

    def click(node):
        bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
        screen = tuple(value + offset for value, offset in zip(point, origin))
        visited = pointer_position(desktop, app, surface, screen)
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, visited)), (point, visited)
        xdotool("click", "1")

    def picker():
        return next((node for root in accessibility if root.name != "arcforge" for node in elements(root)
                     if node.name and node.name.casefold() == "choose a folder for extraction"
                     and node.getRoleName() in ("file chooser", "dialog", "frame")), None)

    def activate_native_button(button):
        actions = button.queryAction()
        for index in range(actions.nActions):
            if actions.getName(index).casefold() in ("click", "press", "activate"):
                assert actions.doAction(index), button.name
                return
        assert button.getState().contains(pyatspi.STATE_DEFAULT), button.name
        keys("Return")

    def accept_folder():
        def action():
            for root in accessibility:
                for node in elements(root):
                    if node.name and node.name.casefold() == "choose a folder for extraction":
                        for button in elements(node):
                            if button.name in ("Open", "Select", "OK") and button.getRoleName() in button_roles:
                                if button.getState().contains(pyatspi.STATE_SENSITIVE):
                                    return button
            return None

        activate_native_button(wait("the OS folder chooser's affirmative button", action))

    def alert_text(title):
        return next((node for root in accessibility if root.name != "arcforge" for node in elements(root)
                     if node.name and title in node.name), None)

    button_roles = ("push button", "button")
    menu_roles = ("menu item", "menu")
    try:
        app = App(application, output / "application", desktop, archive)
        surface = wait("the fixture workspace in focus", workspace)["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(value - coordinate for value, coordinate in zip(ORIGIN_PROBE, anchor))
        wait("the last archive entry", lambda: any(node.getRoleName() == "table row"
             and (node.name or "").split(", ", 1)[0] == NAMES[-1] for node in workspace_nodes()))
        report["stage"] = "choose extraction folder"
        click(wait("the Extract menu button", lambda: control(("Extract",), button_roles)))
        click(wait("the Extract All menu item", lambda: control(("Extract All…", "Extract all…"), menu_roles)))
        chooser = wait("the native folder picker", picker)
        report["folder_picker"] = chooser.name
        if session == "gnome":
            keys("ctrl+l")
            xdotool("type", "--clearmodifiers", str(output))
        accept_folder()
        report["stage"] = "confirm extraction"
        wait("focus after the folder chooser", workspace)
        click(wait("the extraction Continue button", lambda: control(("Continue…",), button_roles)))
        wait("the extraction confirmation alert", lambda: alert_text("Extract archive entries"))
        keys("Return")

        report["stage"] = "late progress"
        report["before_cancel"] = wait("three completed members and an unfinished fourth", lambda: late_sample(target))
        wait("the native progress window showing the write phase", lambda: alert_text("Writing and checking files"))
        cancel = wait("Cancel extraction in native progress", lambda: next(
            (node for root in accessibility if root.name != "arcforge" for node in elements(root)
             if (node.name or "").casefold() == "cancel extraction"
             and node.getRoleName() in button_roles and node.getState().contains(pyatspi.STATE_SENSITIVE)), None))
        desktop.frame().save(output / "01-late-extraction.png")
        activate_native_button(cancel)

        report["stage"] = "canceled extraction report"
        wait("the cancellation report", lambda: alert_text("Extraction canceled")
             or any(node.name and "Extraction canceled" in node.name for node in workspace_nodes()))

        def painted_report():
            image = desktop.frame()
            words = {word["text"].casefold() for word in ocr(image)}
            return image if {"done", "canceled", "incomplete"}.issubset(words) else None

        wait("the report's heading, incomplete-file detail, and Done button on screen",
             painted_report).save(output / "02-canceled-report.png")
        report["retained"] = verify(archive, manifest["archive_sha256"], target)
        assert report["retained"]["partial_bytes"] >= report["before_cancel"]["partial_bytes"]

        report["stage"] = "workspace focus and terminal status"
        keys("Return")
        wait("keyboard focus back in the archive workspace", workspace)
        expected = "Extraction canceled; the new directory retains completed and partial output."
        wait("the retained-output status in the workspace", lambda: next(
            (node for node in workspace_nodes() if node.name == expected), None))
        report["status_text"] = expected
        report["workspace_focused_after_report"] = True
        desktop.frame().save(output / "03-retained-output-status.png")
        report["status"] = "passed"
        report.pop("stage")
    except Exception:
        with suppress(Exception):
            desktop.frame().save(output / "failure.png")
        raise
    finally:
        try:
            if app is not None:
                app.close()
        finally:
            (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
