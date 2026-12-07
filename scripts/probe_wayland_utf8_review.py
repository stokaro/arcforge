"""Replay explicit UTF-8 conversion and recovery on ArcForge Wayland."""

import hashlib
import json
import os
import platform
import subprocess

import pyatspi
from gi.repository import GLib

from check_wayland_archive_close import active_helper, click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, client_origin, rect, showing,
)

from utf8_copy_fixture import ENTRY, OTHER, create_fixture, verify_copy


ARCHIVE = "Filename Review.zip"
CONVERT = "Convert filenames to UTF-8"
STAGE = "Stage UTF-8 conversion"


SAVE_NAME = "Filename Review edited.zip"


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ.get("XDG_SESSION_TYPE") == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    (profile / "settings.json").write_text(json.dumps({
        "appearance": APPEARANCE, "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290},
    }) + "\n")
    fixture = OUTPUT / ARCHIVE
    create_fixture(fixture)
    original = hashlib.sha256(fixture.read_bytes()).hexdigest()
    scratch = OUTPUT / "temp"
    scratch.mkdir()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "TMPDIR": str(scratch),
           "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = OUTPUT / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {"status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine(),
              "input": "XTEST and AT-SPI", "frames": [], "actions": []}

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)

    def workspace():
        return next(((name, item) for name, item in window_state(trace).items()
                     if item["surface"] == state["surface"]), (None, {}))

    def workspace_ready(dirty=False):
        name, item = workspace()
        expected = f"*{title}" if dirty else title
        conversion = showing(root, "1 pending UTF-8 conversion")
        return (name == expected and item.get("keyboard_focus") and selected()
                and bool(conversion) == dirty)

    def untouched():
        return hashlib.sha256(fixture.read_bytes()).hexdigest() == original

    try:
        state = wait("the archive's Wayland surface", lambda: window_state(trace).get(title))
        if not state["keyboard_focus"]:
            click((720 * SCALE, 135 * SCALE))
        wait("the archive owns keyboard input", lambda: workspace()[1].get("keyboard_focus"))
        root = wait("the archive outline", lambda: next(
            (program for program in desktop if showing(program, ENTRY, "table row")
             and showing(program, OTHER, "table row")), None))

        def selected():
            row = showing(root, ENTRY, "table row")
            return row and row.getState().contains(pyatspi.STATE_SELECTED)

        def frame(scene):
            capture(OUTPUT, scene)
            report["frames"].append(scene)

        name_header = wait("the archive Name header", lambda: showing(root, "Name", "column header"))
        unit = rect(name_header)[3] / 27
        origin = client_origin(trace, state["surface"])
        report["client_origin"] = origin

        def click_control(control):
            x, y, width, height = rect(control)
            assert width > 0 and height > 0, control.name
            point = (round((origin[0] + (x + width / 2) / unit) * SCALE),
                     round((origin[1] + (y + height / 2) / unit) * SCALE))
            report["actions"].append({"name": control.name, "role": control.getRoleName(),
                                      "action": "pointer", "point": point})
            click(point)

        def enabled(name):
            node = showing(root, name)
            return node if node and node.getState().contains(pyatspi.STATE_ENABLED) else None

        def open_review():
            key("alt+f")
            command = wait("the enabled conversion command", lambda: enabled(CONVERT + "…"))
            click_control(command)
            wait("the conversion review", lambda: showing(root, CONVERT))
            scope = wait("the selected-entry scope", lambda: enabled("Selected entries / folders"))
            click_control(scope)
            wait("one selected entry and one representation change",
                 lambda: showing(root, "Reviewed entries: 1 · Representation changes: 1"))
            wait("the unchanged proposed display filename",
                 lambda: showing(root, f"Proposed: {ENTRY}"))
            wait("the local and central UTF-8 flag change", lambda: next(
                (node for node in walk(root) if node.name
                 and node.name.startswith("Flags local 0000, central 0000 to 0800")), None))
            return wait("the enabled staging action", lambda: enabled(STAGE))

        row = wait("the original filename row", lambda: showing(root, ENTRY, "table row"))
        click_control(row)
        wait("the named file to be selected", selected)
        open_review()
        frame("01-conversion-review")
        cancel = wait("the review Cancel button", lambda: enabled("Cancel"))
        click_control(cancel)
        wait("the original archive, selected row, and keyboard focus after Cancel", workspace_ready)
        assert not showing(root, CONVERT)
        assert untouched()
        frame("02-after-cancel")
        report["cancel_preserved_archive"] = True

        click_control(open_review())
        wait("one staged conversion on the focused workspace", lambda: workspace_ready(dirty=True))
        assert not showing(root, CONVERT)
        assert untouched()
        frame("03-staged-conversion")

        key("ctrl+z")
        wait("Undo restores the clean workspace and selected row", workspace_ready)
        assert untouched()
        key("ctrl+shift+z")
        wait("Redo restores the single conversion", lambda: workspace_ready(dirty=True))
        assert untouched()
        frame("04-redone-conversion")
        report["one_conversion_undo_redo"] = True

        def chooser():
            if workspace()[1].get("keyboard_focus"):
                return None
            for program in desktop:
                if program.get_process_id() == app.pid:
                    continue
                for node in walk(program):
                    try:
                        if node.getRoleName() not in ("text", "entry"):
                            continue
                        accessible = node.getState()
                        if not all(accessible.contains(flag) for flag in (
                                pyatspi.STATE_FOCUSED, pyatspi.STATE_SHOWING, pyatspi.STATE_EDITABLE)):
                            continue
                        content = node.queryText()
                        if content.getText(0, content.characterCount) == SAVE_NAME:
                            return program.name or node.name
                    except (GLib.Error, LookupError, RuntimeError, NotImplementedError):
                        continue
            return None

        def save_review_button():
            if workspace()[1].get("keyboard_focus"):
                return None
            helper_pids = {active_helper(app, name) for name in
                           ("arcforge-alert-kde", "arcforge-alert-gtk")}
            for program in desktop:
                if program.get_process_id() not in helper_pids or not showing(program, "Save this ZIP copy?"):
                    continue
                detail = next((node for node in walk(program) if node.name
                               and node.name.startswith(f"Destination\n{destination}\n")), None)
                if detail is not None:
                    return (showing(program, "Save Copy", "push button")
                            or showing(program, "Save Copy", "button"))
            return None

        destination = OUTPUT / SAVE_NAME
        key("ctrl+shift+s")
        report["chooser_application"] = wait("the native Save As filename", chooser)
        frame("05-owned-save-as")
        key("Return")
        accept = wait("the owned native Save Copy confirmation", save_review_button)
        assert not destination.exists() and untouched()
        # The workspace's busy indicator can animate behind the native dialog.
        subprocess.run(["import", "-window", "root", str(OUTPUT / "06-save-review.png")],
                       check=True, timeout=8)
        report["frames"].append("06-save-review")
        action = accept.queryAction()
        assert next((action.doAction(index) for index in range(action.nActions)
                     if action.getName(index) in ("click", "press")), False)
        wait("the saved copy reopens on the original Wayland surface", lambda: (
            destination.is_file() and workspace()[0] == f"{SAVE_NAME} — ArcForge"
            and workspace()[1].get("keyboard_focus") and showing(root, ENTRY, "table row")))
        verify_copy(fixture, destination)
        assert untouched()
        frame("07-saved-copy")
        report["saved_copy_verified"] = True
        report.update(status="verified", selection_preserved=True, source_unchanged=True,
                      fixture_sha256=original)
    except Exception as error:
        report["failure"] = str(error)
        report["accessible_nodes"] = [
            (node.getRoleName(), node.name,
             node.getState().contains(pyatspi.STATE_SHOWING),
             node.getState().contains(pyatspi.STATE_ENABLED))
            for program in desktop for node in walk(program) if node.name
        ]
        if app.poll() is None:
            subprocess.run(["import", "-window", "root", str(OUTPUT / "failure.png")],
                           check=False, timeout=8)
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
