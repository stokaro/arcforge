"""Verify Stop after starting Test Archive through ArcForge on Wayland."""

import hashlib
import json
import os
import platform
import subprocess

import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, client_origin, rect, showing,
)


ARCHIVE = "Stop Replay.zip"
ENTRY = "notes.txt"
TESTING = f"Testing “{ARCHIVE}”…"
CANCELED = f"The test of “{ARCHIVE}” was cancelled."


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
    fixture = Path(os.environ["ARCFORGE_STOP_FIXTURE"])
    assert fixture.is_file() and fixture.name == ARCHIVE
    original = hashlib.sha256(fixture.read_bytes()).hexdigest()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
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
        return window_state(trace).get(title)

    try:
        state = wait("the archive's Wayland surface", workspace)
        if not state["keyboard_focus"]:
            click((720 * SCALE, 135 * SCALE))
        wait("the archive owns keyboard input", lambda: workspace()["keyboard_focus"])
        root = wait("the archive outline", lambda: next(
            (program for program in desktop if showing(program, ENTRY, "table row")
             and showing(program, "data-1.bin", "table row")), None))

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

        row = wait("the notes row", lambda: showing(root, ENTRY, "table row"))
        click_control(row)
        wait("notes.txt to be selected", selected)
        key("alt+f")

        def test_archive_menu_item():
            return next((node for node in walk(root) if node.name
                         and node.name.casefold() == "test archive"
                         and node.getState().contains(pyatspi.STATE_SHOWING)
                         and node.getState().contains(pyatspi.STATE_ENABLED)), None)

        test_command = wait("Test Archive in the File menu", test_archive_menu_item)
        frame("03-test-archive-command")
        click_control(test_command)

        def enabled_stop():
            status = next((node.name for node in walk(root) if node.name
                           and node.name.startswith(TESTING)
                           and node.getState().contains(pyatspi.STATE_SHOWING)), None)
            button = showing(root, "Stop")
            if status and button and button.getState().contains(pyatspi.STATE_ENABLED):
                report["observed_progress"] = status
                return button

        stop = wait("the enabled Stop button during Test Archive", enabled_stop)
        frame("04-testing-with-stop")
        click_control(stop)
        wait("the canceled test status", lambda: showing(root, CANCELED))
        assert not showing(root, "Stop")
        assert workspace()["keyboard_focus"] and selected()
        assert hashlib.sha256(fixture.read_bytes()).hexdigest() == original
        frame("05-canceled-test")
        report.update(status="verified", selection_preserved=True, source_unchanged=True,
                      fixture_sha256=original, stop_clicked_during_in_flight_test=True, result=CANCELED)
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
