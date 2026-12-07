"""Measure archive list sizing through the View menu in a disposable Wayland session."""

import json
import os
import platform
import subprocess
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_wayland_archive_go import walk
from check_wayland_window_captions import capture, key, wait, window_state
from probe_wayland_column_settings import (
    APPLICATION, APPEARANCE, OUTPUT, SCALE, SOURCE, click, client_origin, mouse, pointer_position, rect, showing,
)

ENTRIES = ("Saffron.txt", "Tamarind.txt", "Vanilla.txt")
COMMAND = "Large list icons"


def run():
    assert os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    assert os.environ["XDG_SESSION_TYPE"] == "wayland"
    OUTPUT.mkdir()
    profile = OUTPUT / "portable"
    profile.mkdir()
    settings = profile / "settings.json"
    settings.write_text(json.dumps({
        "appearance": APPEARANCE,
        "window": {"width": 1180, "height": 680},
        "pane_sizes": {"favorites": 180, "inspector": 290},
        "large_list_icons": False,
    }) + "\n")

    fixture = OUTPUT / "IconSize.zip"
    with ZipFile(fixture, "x") as archive:
        for name in ENTRIES:
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), f"List icon fixture for {name}\n")
    original = fixture.read_bytes()
    title = f"{fixture.name} — ArcForge"
    environment = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(profile), "WAYLAND_DEBUG": "client"}
    environment.pop("DISPLAY")
    desktop = pyatspi.Registry.getDesktop(0)
    process = None
    traces = []
    report = {
        "status": "failed", "source_commit": SOURCE, "desktop": os.environ["XDG_CURRENT_DESKTOP"],
        "architecture": platform.machine(), "appearance": APPEARANCE, "display_scale": SCALE,
        "input": "XTEST to nested Wayland", "measurements": {}, "menu_focus": [],
    }

    def stop():
        if process and process.poll() is None:
            process.terminate()
            process.wait(timeout=10)

    def launch(index):
        nonlocal process
        trace = OUTPUT / f"wayland-{index}.log"
        traces.append(trace)
        with trace.open("wb") as stream:
            process = subprocess.Popen([APPLICATION, fixture], env=environment,
                                       stdout=stream, stderr=subprocess.STDOUT)
        state = wait("ArcForge Wayland surface", lambda: window_state(trace).get(title))
        if not state["keyboard_focus"]:
            click((720 * SCALE, 135 * SCALE))
            wait("ArcForge keyboard ownership", lambda: window_state(trace).get(title, {}).get("keyboard_focus"))
        root = wait("Archive Name heading and rows", lambda: next(
            (app for app in desktop if showing(app, "Name", "column header")
             and all(showing(app, name) for name in ENTRIES)), None))
        unit = rect(showing(root, "Name", "column header"))[3] / 27
        assert 0.85 <= unit <= 2.15, unit
        return root, trace, state, unit

    def archive_row(root, name):
        return next((node for node in walk(root)
                     if node.name == name and node.getRoleName() in {"row", "table row", "tree item"}
                     and node.getState().contains(pyatspi.STATE_SHOWING)), None)

    def sampled(root, trace, unit):
        header = showing(root, "Name", "column header")
        rows = [archive_row(root, name) for name in ENTRIES]
        if header is None or any(row is None for row in rows):
            return None
        rectangles = [rect(row) for row in rows]
        pitches = [(bottom[1] - top[1]) / unit for top, bottom in zip(rectangles, rectangles[1:])]
        if min(pitches) <= 0 or abs(pitches[0] - pitches[1]) > 1:
            return None
        return {
            "header_height_points": rect(header)[3] / unit,
            "row_pitch_points": round(sum(pitches) / 2, 2),
            "selected_names": [row.name for row in rows if row.getState().contains(pyatspi.STATE_SELECTED)],
            "wayland_keyboard_focus": window_state(trace).get(title, {}).get("keyboard_focus", False),
        }

    def change(root, trace, want_large, expected_pitch):
        key("alt+v")
        wait("View menu with Outline", lambda: showing(root, "Outline"))
        seen = []
        report["menu_focus"].append(seen)
        for _ in range(32):
            focus = [
                node.name for node in walk(root)
                if node.name and node.getState().contains(pyatspi.STATE_FOCUSED)
                and node.getState().contains(pyatspi.STATE_SHOWING)
            ]
            if not seen or focus != seen[-1]:
                seen.append(focus)
            option = showing(root, COMMAND)
            if COMMAND in focus and option and option.getState().contains(pyatspi.STATE_SENSITIVE):
                capture(OUTPUT, "02-turn-on-menu" if want_large else "05-turn-off-menu")
                key("Return")
                break
            key("Down")
            time.sleep(0.15)
        else:
            raise AssertionError(f"View never focused {COMMAND}: {seen}")

        def saved():
            values = json.loads(settings.read_text())
            return values if values.get("large_list_icons") is want_large else None

        wait(f"Large list icons persisted as {want_large}", saved)

        def changed_size():
            value = sampled(root, trace, unit)
            if not value or value["selected_names"] != [ENTRIES[0]] or not value["wayland_keyboard_focus"]:
                return None
            if abs(value["row_pitch_points"] - expected_pitch) > 1:
                return None
            return value

        return wait(f"selected row pitch of {expected_pitch} points", changed_size)

    def select_first(root, trace, state, unit):
        origin = client_origin(trace, state["surface"])
        entry = wait("first archive row", lambda: archive_row(root, ENTRIES[0]))
        x, y, width, height = rect(entry)
        local = (x + min(width * 0.35, 38 * unit), y + height / 2)
        target = tuple(round((offset + value / unit) * SCALE) for offset, value in zip(origin, local))
        mouse("mousemove", *target)
        def received():
            observed = pointer_position(trace, state["surface"])
            if observed and all(abs(axis - value / unit) <= 3 for axis, value in zip(observed, local)):
                return observed
            return None

        observed = wait("pointer at the first archive row", received)
        report.setdefault("selection_targets", []).append({"sent": target, "received": observed,
            "at_spi_rect": [x, y, width, height], "accessibility_units_per_point": unit})
        mouse("mousedown", 1, "sleep", 0.12, "mouseup", 1)
        key("Home")
        def selected():
            row = archive_row(root, ENTRIES[0])
            return row and row.getState().contains(pyatspi.STATE_SELECTED)

        wait("selected first archive row after the focused Home key", selected)

    try:
        root, trace, state, unit = launch(1)
        select_first(root, trace, state, unit)
        before = wait("initial row pitch", lambda: sampled(root, trace, unit))
        assert before["selected_names"] == [ENTRIES[0]] and before["wayland_keyboard_focus"], before
        assert before["row_pitch_points"] < 35, before
        report["measurements"]["initial"] = before
        capture(OUTPUT, "01-standard-icons")

        enlarged = change(root, trace, True, 36)
        report["measurements"]["enlarged"] = enlarged
        capture(OUTPUT, "03-large-icons")
        stop()

        root, trace, state, unit = launch(2)
        select_first(root, trace, state, unit)
        restored = wait("large row pitch after restart", lambda: sampled(root, trace, unit))
        assert abs(restored["row_pitch_points"] - enlarged["row_pitch_points"]) <= 1, restored
        report["measurements"]["restored"] = restored
        capture(OUTPUT, "04-after-restart")

        standard = change(root, trace, False, before["row_pitch_points"])
        report["measurements"]["restored_standard"] = standard
        capture(OUTPUT, "06-restored-standard-icons")
        for wire in traces:
            events = wire.read_text(errors="replace")
            assert (f".set_buffer_scale({SCALE})" in events
                    or f".preferred_scale({120 * SCALE})" in events
                    or (SCALE == 1 and ".preferred_scale(" not in events)), "Unexpected client scale"
        assert fixture.read_bytes() == original
        report["status"] = "passed"
    except Exception as error:
        report["failure"] = str(error)
        if process and process.poll() is None:
            try:
                capture(OUTPUT, "failure")
            except (OSError, subprocess.SubprocessError):
                pass
        raise
    finally:
        report["archive_unchanged"] = fixture.read_bytes() == original
        (OUTPUT / "replay.json").write_text(json.dumps(report, indent=2) + "\n")
        stop()


if __name__ == "__main__":
    run()
