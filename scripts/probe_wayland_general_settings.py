"""Verify General Settings review, command catalog, and workspace reset on Wayland."""

import csv
import json
import os
import platform
import subprocess

import pyatspi
from gi.repository import GLib

from check_wayland_archive_close import active_helper, click
from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from generate_filename_workflow_fixture import archive as zip_bytes
from probe_wayland_column_settings import (APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE,
                                           mouse, pointer_position, rect)


ARCHIVE = "General Settings Review.zip"
SETTINGS = "ArcForge Settings"
CATALOG = "ArcForge Command Availability"
STABLE_ENTRY = "Guide.txt"
FOLDER = "ZFolder"
ENCODING = "CP850 (DOS Latin-1)"
AUTOMATIC = "Automatic (use filename evidence)"
OWNED_SETTINGS = {"appearance": APPEARANCE, "folders_first": True}
EXTENSION = {"settings_probe": {"keep": True}}
BUTTON_ROLES = {"button", "push button"}


def normalize(name):
    return name.rstrip(".…").casefold()


def matching(desktop, name, roles=None, enabled=False, pid=None):
    for program in desktop:
        if pid is not None and program.get_process_id() != pid:
            continue
        for node in walk(program):
            try:
                if name is not None and normalize(node.name or "") != normalize(name):
                    continue
                if roles and node.getRoleName() not in roles:
                    continue
                state = node.getState()
                if state.contains(pyatspi.STATE_SHOWING) and (
                    not enabled or state.contains(pyatspi.STATE_ENABLED)
                ):
                    return node
            except (RuntimeError, LookupError, GLib.Error):
                continue
    return None


def activate(control):
    action = control.queryAction()
    for index in range(action.nActions):
        name = action.getName(index).casefold()
        if name in {"click", "press", "activate"}:
            assert action.doAction(index), (control.name, name)
            return name
    raise AssertionError(f"No activation action for {control.name!r} ({control.getRoleName()})")


def catalog_scrollbar(frame):
    # Use raw OCR in both appearances. A global dark-text threshold can
    # erase a small light label in Breeze Dark.
    output = subprocess.check_output(
        ["tesseract", str(frame), "stdout", "--psm", "11", "tsv"],
        text=True, stderr=subprocess.DEVNULL, timeout=9)
    records = list(csv.DictReader(output.splitlines(), delimiter="\t"))
    heading = next((record for record in records if record["text"].casefold() == "gui"), None)
    if heading is None:
        raise AssertionError("The composed window does not show the catalog header")
    heading_y = int(heading["top"])
    label = next((record for record in records if record["text"].casefold() == "version"
                  and 20 * SCALE < int(record["top"]) - heading_y < 60 * SCALE), None)
    if label is None:
        raise AssertionError("The composed catalog does not show the first command")
    y = int(label["top"]) + int(label["height"]) // 2
    # Sample the narrow scrollbar region at the right of the 640-point
    # catalog client. Its thumb is vertically continuous across this row.
    left = int(heading["left"]) + 600 * SCALE
    width = 30 * SCALE
    # Sample lower down the grip, away from the composed pointer image.
    crop = f"{width}x9+{left}+{y + 24 * SCALE - 4}"
    pixels = subprocess.check_output(["convert", str(frame), "-crop", crop, "+repage",
                                      "-colorspace", "gray", "-depth", "8", "gray:-"], timeout=6)
    if len(pixels) != width * 9:
        raise AssertionError("The expected scrollbar region is outside the desktop frame")
    columns = [sum(pixels[x::width]) / 9 for x in range(width)]
    background = sum(columns[:4 * SCALE]) / (4 * SCALE)
    spans = []
    start = None
    for x, value in enumerate(columns):
        if abs(value - background) >= 30:
            if start is None:
                start = x
        elif start is not None:
            if 1 <= x - start <= 12 * SCALE:
                spans.append((start, x))
            start = None
    if not spans:
        raise AssertionError("The catalog scrollbar thumb was not visible")
    begin, end = max(spans, key=lambda span: span[1] - span[0])
    center = (begin + end) // 2
    if end - begin <= 3 * SCALE:
        # The idle line is anchored to the edge of the expanded region.
        # Approach the control on its content side to engage the full grip.
        center -= 4 * SCALE
    return left + center, y


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ["XDG_SESSION_TYPE"] == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    settings_file = profile / "settings.json"
    settings_file.write_text(json.dumps({
        **OWNED_SETTINGS, **EXTENSION,
        "window": {"width": 1180, "height": 680},
    }) + "\n")

    fixture = OUTPUT / ARCHIVE
    fixture.write_bytes(zip_bytes([
        (b"Legacy-S\x9bren.txt", 0, b"Legacy path\n", b""),
        (STABLE_ENTRY.encode(), 0, b"Stable path\n", b""),
        (f"{FOLDER}/Child.txt".encode(), 0, b"Nested path\n", b""),
    ]))
    original = fixture.read_bytes()
    trace = OUTPUT / "wayland-client.log"
    env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    env.pop("DISPLAY", None)
    desktop = pyatspi.Registry.getDesktop(0)
    title = f"{ARCHIVE} — ArcForge"
    report = {
        "status": "failed", "source_commit": SOURCE, "desktop": env["XDG_CURRENT_DESKTOP"],
        "appearance": APPEARANCE, "display_scale": SCALE, "architecture": platform.machine(),
        "frames": [], "reset_helpers": [],
    }

    def scene(name):
        capture(OUTPUT, name)
        report["frames"].append(f"{name}.png")

    def live_settings():
        try:
            return json.loads(settings_file.read_text())
        except (FileNotFoundError, json.JSONDecodeError):
            return {}

    def has_markers():
        saved = live_settings()
        return all(saved.get(name) == value for name, value in (OWNED_SETTINGS | EXTENSION).items())

    def has_reset():
        saved = live_settings()
        return (all(name not in saved for name in OWNED_SETTINGS)
                and all(saved.get(name) == value for name, value in EXTENSION.items()))

    def control(name, roles=None, enabled=True):
        return wait(f"the visible {name} control", lambda: matching(desktop, name, roles, enabled))

    def folder_precedes_file(expected):
        folder = matching(desktop, FOLDER, {"table row"})
        stable = matching(desktop, STABLE_ENTRY, {"table row"})
        if folder is None or stable is None:
            return False
        folder_y, stable_y = rect(folder)[1], rect(stable)[1]
        return folder_y != stable_y and (folder_y < stable_y) == expected

    with trace.open("wb") as stream:
        app = subprocess.Popen([APPLICATION, fixture], env=env, stdout=stream, stderr=subprocess.STDOUT)

    def helper():
        return next(((name, pid) for name in ("arcforge-alert-kde", "arcforge-alert-gtk")
                     if (pid := active_helper(app, name))), None)

    try:
        initial = wait("the archive toplevel", lambda: window_state(trace).get(title))

        def workspace():
            current = window_state(trace).get(title, {})
            return current.get("surface") == initial["surface"] and current.get("keyboard_focus")

        def launcher():
            key("ctrl+comma")
            state = wait("keyboard focus in the separate Settings toplevel", lambda: (
                (value := window_state(trace).get(SETTINGS)) and value["keyboard_focus"] and value
            ))
            assert state["surface"] != initial["surface"]
            control("Archive filename fallback", enabled=False)

        def open_reset():
            launcher()
            activate(control("Reset Workspace Settings", BUTTON_ROLES))
            name, pid = wait("the packaged reset alert helper", helper)
            report["reset_helpers"].append(name)

            def reset_button():
                if workspace() or not matching(desktop, "Reset ArcForge settings?", pid=pid):
                    return None
                # The GTK button exposes the native action even when the
                # bridge reports sensitivity without the enabled state.
                return matching(desktop, "Reset Settings", BUTTON_ROLES, pid=pid)

            return wait("the Reset Settings button in the focused native confirmation", reset_button)

        def open_fallback_menu():
            picker = wait("the Settings encoding combo box", lambda: matching(
                desktop, None, {"combo box"}, enabled=True, pid=app.pid))
            activate(picker)
            automatic = control(AUTOMATIC, {"toggle button"})
            assert automatic.getState().contains(pyatspi.STATE_PRESSED), automatic.name

        if not initial["keyboard_focus"]:
            click((720 * SCALE, 135 * SCALE))
        wait("archive keyboard focus", workspace)
        wait("the seeded folders-first order", lambda: folder_precedes_file(True))
        wait("the seeded settings values", has_markers)

        launcher()
        scene("01-general")
        open_fallback_menu()
        activate(control(ENCODING))
        control("Review the affected paths before applying a reading choice. The original archive is preserved.",
                enabled=False)
        control("Apply", BUTTON_ROLES)
        control("Proposed: Legacy-Søren.txt", enabled=False)
        scene("02-filename-review")
        activate(control("Cancel", BUTTON_ROLES))
        wait("the original archive focus after canceling the filename review", workspace)
        control(STABLE_ENTRY, {"table row"}, enabled=False)
        launcher()
        open_fallback_menu()
        key("Escape")
        wait("Settings to remain focused after closing the encoding choices", lambda: (
            window_state(trace).get(SETTINGS, {}).get("keyboard_focus")
            and matching(desktop, AUTOMATIC) is None))
        report["filename_review_cancel_kept_choice"] = True

        activate(control("Command availability", BUTTON_ROLES))
        catalog = wait("the separate focused Command Availability window", lambda: (
            (value := window_state(trace).get(CATALOG)) and value["keyboard_focus"] and value
        ))
        assert catalog["surface"] != initial["surface"]
        control("GUI and CLI share this command catalogue.", enabled=False)
        scene("03-command-availability")

        frame = OUTPUT / "03-command-availability.png"
        x, y = catalog_scrollbar(frame)
        mouse("mousemove", x, y, "sleep", 0.25)
        scene("03a-command-availability-hover")
        # The floating thumb expands inward on hover. Grab the center of
        # the expanded thumb so the press cannot start a text selection.
        x, y = catalog_scrollbar(OUTPUT / "03a-command-availability-hover.png")
        mouse("mousemove", x, y, "sleep", 0.18)
        wait("the pointer over the catalog scrollbar",
             lambda: pointer_position(trace, catalog["surface"]))
        report["catalog_scrollbar_grab"] = [x, y]
        mouse("mousedown", 1)
        try:
            args = []
            for step in range(1, 13):
                args.extend(("mousemove", x, y + 22 * SCALE * step, "sleep", 0.06))
            mouse(*args)
        finally:
            mouse("mouseup", 1)
        report["catalog_scroll_source"] = "native vertical scrollbar drag"
        scene("03b-command-availability-bottom")
        composed = subprocess.check_output(
            ["tesseract", str(OUTPUT / "03b-command-availability-bottom.png"), "stdout", "--psm", "11"],
            text=True, stderr=subprocess.DEVNULL, timeout=9).casefold()
        assert "compute or check sha-256" in " ".join(composed.split()), (
            "The composed catalog does not show the last command after dragging the scrollbar")
        control("Compute or check SHA-256 of ZIP entry bytes in the CLI", enabled=False)
        key("Escape")
        wait("the catalog to close and restore archive focus",
             lambda: CATALOG not in window_state(trace) and workspace())
        report["catalog_scroll_and_focus_return"] = True

        open_reset()
        scene("04-reset-confirmation")
        key("Escape")
        wait("the native reset alert to close on Escape", lambda: helper() is None)
        wait("the original archive focus after canceling Reset", workspace)
        assert has_markers(), live_settings()
        assert folder_precedes_file(True)
        assert fixture.read_bytes() == original
        report["reset_cancel_kept_settings"] = True

        activate(open_reset())
        wait("the native reset alert to close after confirmation", lambda: helper() is None)
        wait("the archive after confirming Reset", workspace)
        wait("the owned settings to be removed and the unknown setting to remain", has_reset)
        wait("the default name order after reset", lambda: folder_precedes_file(False))
        scene("05-reset-confirmed")
        assert fixture.read_bytes() == original
        report.update(status="verified", reset_preserved_unknown_setting=True, source_unchanged=True)
    except Exception as error:
        report["reason"] = str(error)
        report["live_windows"] = window_state(trace)
        try:
            report["visible_controls"] = [
                (node.name, node.getRoleName())
                for root in desktop for node in walk(root)
                if node.name and node.getState().contains(pyatspi.STATE_SHOWING)
            ][:180]
            subprocess.run(["import", "-window", "root", str(OUTPUT / "failure.png")],
                           timeout=6, check=True)
        except (RuntimeError, GLib.Error, subprocess.SubprocessError):
            pass
        raise
    finally:
        (OUTPUT / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        if app.poll() is None:
            app.terminate()
            app.wait(timeout=10)


if __name__ == "__main__":
    run()
