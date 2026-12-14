"""Measure interactive open, search, and selection in a 100,000-entry ZIP."""

from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import sys
import time

import pyatspi
from gi.repository import GLib

from check_linux_archive_selection import ORIGIN_PROBE, PARK, pointer_position
from check_wayland_archive_go import editor_values, keys, walk
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from generate_archive_index_fixture import ENTRY_COUNT, generate

NAME = "Index 100000.zip"
TITLE = f"{NAME} — ArcForge"
SEARCHES = ("match-099900.txt", "item-055555.txt", "match-010000.txt")
STATUS_ALL = f"{ENTRY_COUNT} visible rows · {ENTRY_COUNT} archive entries"
STATUS_FILTERED = f"1 visible row · {ENTRY_COUNT} archive entries · Search active"
POLL_SECONDS = 0.025


def observe(description, predicate, started=None):
    start = time.monotonic() if started is None else started
    deadline = max(time.monotonic(), start) + 35
    while time.monotonic() < deadline:
        try:
            if value := predicate():
                return value, round(time.monotonic() - start, 4)
        except GLib.Error as error:
            if "The application no longer exists" not in error.message:
                raise
        time.sleep(POLL_SECONDS)
    raise AssertionError(f"Timed out waiting for {description}.")


def peak_rss(pid):
    status = Path(f"/proc/{pid}/status").read_text()
    entry = re.search(r"^VmHWM:\s+(\d+) kB$", status, re.MULTILINE)
    assert entry, "The OS did not report the GUI process peak RSS."
    return int(entry[1]) * 1024


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    if session not in {"gnome", "plasma"} or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("Use the disposable Wayland session from run_linux_desktop_replay.sh.")
    output.mkdir()
    fixture = output / NAME
    generate(fixture)
    original = hashlib.sha256(fixture.read_bytes()).hexdigest()
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    cpu = re.search(r"^model name\s*:\s*(.+)$", Path("/proc/cpuinfo").read_text(), re.MULTILINE)
    report = {"source": source, "binary_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
              "fixture_sha256": original, "fixture_entries": ENTRY_COUNT, "fixture_bytes": fixture.stat().st_size,
              "session": session, "outer_pixels": desktop.size, "status": "failed", "searches": [],
              "host": {"os": platform.freedesktop_os_release()["PRETTY_NAME"], "architecture": platform.machine(),
                       "cpu": cpu[1] if cpu else None, "available_logical_cpus": len(os.sched_getaffinity(0)),
                       "runner_image": os.environ.get("ImageVersion")},
              "observer_poll_sleep_ms": POLL_SECONDS * 1000,
              "timing_scope": "Warm-cache probe wall time, including desktop input and AT-SPI observation. "
                              "Open also includes isolated profile setup. Peak RSS covers all measured GUI actions."}
    app = None

    def state():
        app.alive()
        return window_state(app.trace).get(TITLE, {})

    def workspace():
        return next((entry for entry in accessibility if entry.name == "arcforge"), None)

    def nodes():
        root = workspace()
        return walk(root) if root is not None else ()

    def node(name, role=None):
        return next((entry for entry in nodes() if entry.name == name and (role is None or entry.getRoleName() == role)
                     and entry.getState().contains(pyatspi.STATE_SHOWING)), None)

    def search_focus():
        root = workspace()
        return tuple(editor_values(root, focused_only=True)) if root is not None else ()

    def selected(name):
        entry = node(name, "table row")
        return entry and entry.getState().contains(pyatspi.STATE_SELECTED)

    def capture(name):
        desktop.move(PARK)
        desktop.frame().save(output / f"{name}.png")

    try:
        started = time.monotonic()
        app = App(application, output / "application", desktop, fixture)
        _, report["open_to_accessible_rows_seconds"] = observe(
            "all archive entries and the first visible file",
            lambda: state().get("keyboard_focus") and node(STATUS_ALL) and node("item-000001.txt", "table row"), started)
        surface = state()["surface"]
        capture("01-large-archive")
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
        desktop.move(PARK)

        for index, name in enumerate(SEARCHES):
            input_start = time.monotonic()
            keys("ctrl+f")
            _, focus_elapsed = observe("archive Search to take focus", search_focus, input_start)
            keys("ctrl+a")
            input_start = time.monotonic()
            xdotool("type", "--clearmodifiers", "--delay", "0", name)
            result, filter_elapsed = observe(f"the single matching file {name}",
                                             lambda: name in search_focus() and node(STATUS_FILTERED)
                                             and node(name, "table row"), input_start)
            if index == 0:
                capture("02-search-result")
            bounds = result.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            point = (bounds.x + min(60, bounds.width // 2), bounds.y + bounds.height // 2)
            screen_point = tuple(value + offset for value, offset in zip(point, origin))
            actual = pointer_position(desktop, app, surface, screen_point)
            assert all(abs(expected - observed) <= 1 for expected, observed in zip(point, actual)), (point, actual)
            assert not selected(name), f"The exact result was already selected before the click: {name}"
            input_start = time.monotonic()
            xdotool("mousedown", "1", "mouseup", "1")
            _, selection_elapsed = observe(f"the matching file {name} to report selected", lambda: selected(name), input_start)
            report["searches"].append({"query": name, "matches": 1, "search_focus_seconds": focus_elapsed,
                                       "query_to_accessible_result_seconds": filter_elapsed,
                                       "click_to_accessible_selection_seconds": selection_elapsed})
        capture("03-selected-result")
        assert state().get("surface") == surface and state().get("keyboard_focus")
        report["gui_process_peak_rss_bytes"] = peak_rss(app.process.pid)
        report["wayland"] = app.scale_record()
        assert hashlib.sha256(fixture.read_bytes()).hexdigest() == original
        report["archive_unchanged"] = True
        report["status"] = "passed"
    except (AssertionError, GLib.Error, OSError) as error:
        report["failure"] = str(error)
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
