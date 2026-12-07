"""Verify CRC32, SHA-256, and clean Test Archive through ArcForge on Wayland."""

import hashlib
import json
import os
import platform
import subprocess
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_close import click
from check_wayland_archive_go import walk
from check_wayland_detached_preview import activate, clipboard
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, showing


ARCHIVE = "Checksum Replay.zip"
ENTRY = "Checksum.txt"
PAYLOAD = b"abc"
CRC32 = b"352441c2"
SHA256 = hashlib.sha256(PAYLOAD).hexdigest().encode()
CLEAN_STATUS = f"Tested “{ARCHIVE}”: all 2 entries are intact."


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
    with ZipFile(fixture, "x") as archive:
        for name, body in [(ENTRY, PAYLOAD), ("Notes.txt", b"Second synthetic entry.\n")]:
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), body)
        assert archive.getinfo(ENTRY).CRC == int(CRC32, 16)

    original = fixture.read_bytes()
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    trace = OUTPUT / "wayland-client.log"
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {"status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
              "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine(),
              "input": "XTEST and AT-SPI", "frames": [], "actions": [], "menu_focus": []}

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
             and showing(program, "Notes.txt", "table row")), None))

        def selected():
            row = showing(root, ENTRY, "table row")
            return row and row.getState().contains(pyatspi.STATE_SELECTED)

        def press(name, role=None):
            control = wait(f"the enabled {name} control", lambda: find_enabled(root, name, role))
            report["actions"].append(activate(control))

        def find_enabled(program, name, role):
            control = showing(program, name, role)
            return control if control and control.getState().contains(pyatspi.STATE_ENABLED) else None

        def frame(scene):
            capture(OUTPUT, scene)
            report["frames"].append(scene)

        key("Down")
        wait("Checksum.txt to be selected", selected)
        press("Info")
        wait("the checksum algorithm and its original value", lambda: showing(root, "CRC32"))
        press("Copy CRC32")
        wait("the recorded CRC32 on the Wayland clipboard", lambda: clipboard() == CRC32)
        report["crc32_copied"] = True

        press("CRC32")
        wait("the alternative SHA-256 algorithm", lambda: showing(root, "SHA-256"))
        frame("01-checksum-menu")
        press("SHA-256")
        press("Compute")
        wait("the exact rendered SHA-256", lambda: showing(root, SHA256.decode()))
        press("Copy SHA-256")
        wait("the exact SHA-256 on the Wayland clipboard", lambda: clipboard() == SHA256)
        report["sha256_copied"] = True
        assert selected()
        frame("02-computed-sha256")

        key("alt+f")
        wait("the File menu", lambda: any(
            node.name.casefold() == "test archive" and node.getState().contains(pyatspi.STATE_SHOWING)
            for node in walk(root) if node.name))
        for _ in range(45):
            labels = [node.name for node in walk(root) if node.name
                      and node.getState().contains(pyatspi.STATE_SHOWING)
                      and node.getState().contains(pyatspi.STATE_FOCUSED)]
            if not report["menu_focus"] or labels != report["menu_focus"][-1]:
                report["menu_focus"].append(labels)
            if any(label.casefold() == "test archive" for label in labels):
                frame("03-test-archive-command")
                key("Return")
                break
            key("Down")
            time.sleep(0.13)
        else:
            raise AssertionError("File menu did not focus Test Archive")

        wait("the clean two-entry result", lambda: showing(root, CLEAN_STATUS))
        assert workspace()["keyboard_focus"] and selected()
        assert fixture.read_bytes() == original
        frame("04-clean-test")
        report.update(status="verified", clean_entries=2, selection_preserved=True,
                      source_unchanged=True)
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
