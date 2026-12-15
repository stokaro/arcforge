"""Verify actual Inspector pixels and fallback bytes on a native Wayland desktop."""

from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import sys
import time

import pyatspi
from gi.repository import GLib

from check_linux_archive_selection import ORIGIN_PROBE, PARK, pointer_position
from check_wayland_archive_go import editor_values, keys, wait, walk
from check_wayland_pane_replay import App, CLIENT, Desktop, PANES
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool


def witness(frame, region, swatches, separation):
    pixels = frame.load()
    left, top, right, bottom = region
    counts = [0, 0]
    positions = [0, 0]
    for y in range(top, bottom, 4):
        for x in range(left, right, 4):
            value = pixels[x, y]
            for index, swatch in enumerate(swatches):
                if all(abs(actual - expected) <= 38 for actual, expected in zip(value, swatch)):
                    counts[index] += 1
                    positions[index] += x - left
    if min(counts) < 32:
        return None
    centers = [round(total / count, 1) for total, count in zip(positions, counts)]
    if centers[1] - centers[0] < separation:
        return None
    return {"samples": counts, "horizontal_centers": centers}


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    fixtures = Path(os.environ["ARCFORGE_RASTER_FIXTURES"])
    manifest = json.loads((fixtures / "raster-manifest.json").read_text())
    archive = fixtures / manifest["archive"]
    original = archive.read_bytes()
    assert hashlib.sha256(original).hexdigest() == manifest["sha256"]
    output.mkdir()
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {
        "source": source, "session": session, "outer_pixels": desktop.size,
        "binary_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
        "fixture_sha256": manifest["sha256"], "status": "failed", "cases": {}, "failures": {},
    }
    app = None

    def workspace_root():
        app.alive()
        return next((node for node in accessibility if node.name == "arcforge"), None)

    def nodes():
        root = workspace_root()
        return walk(root) if root is not None else ()

    def focused_search():
        root = workspace_root()
        return tuple(editor_values(root, focused_only=True)) if root is not None else ()

    def guarded(predicate):
        try:
            return predicate()
        except GLib.Error as error:
            if "The application no longer exists" not in error.message:
                raise
            app.alive()
            return None

    def node_matching(name, role=None, contains=False):
        for node in nodes():
            if role and node.getRoleName() != role:
                continue
            label = node.name or ""
            if (name in label if contains else name == label) and node.getState().contains(pyatspi.STATE_SHOWING):
                return node
        return None

    def wait_node(description, *args, **kwargs):
        return wait(description, lambda: guarded(lambda: node_matching(*args, **kwargs)))

    def click(node):
        bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
        assert bounds.width > 0 and bounds.height > 0, node.name
        screen = tuple(value + offset for value, offset in zip(point, origin))
        arrived = pointer_position(desktop, app, surface, screen)
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, arrived)), (point, arrived)
        xdotool("click", "1")
        desktop.move(PARK)

    def is_selected(label):
        row = node_matching(label, "table row")
        return row is not None and row.getState().contains(pyatspi.STATE_SELECTED)

    def select(label):
        row = wait_node(f"the {label} row", label, "table row")
        if not is_selected(label):
            click(row)
        wait(f"{label} selection", lambda: guarded(lambda: is_selected(label)))

    try:
        app = App(application, output / "workspace", desktop, archive)
        title = f"{archive.name} — ArcForge"
        workspace = wait("focused archive window",
                         lambda: (state := window_state(app.trace).get(title, {})) and state.get("keyboard_focus") and state)
        surface = workspace["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
        right = origin[0] + CLIENT[0]
        region = (right - PANES[1] + 8, origin[1] + 105, right - 8, origin[1] + 380)
        report["inspector_sample_bounds"] = region

        for specimen in manifest["supported"]:
            name = specimen["name"]
            case = specimen["format"]
            select(name)
            started = time.monotonic()
            # Both debug Wayland runners were still decoding this 48 MP file
            # after eight seconds. Keep the smaller specimens on the short bound.
            deadline = started + (30 if case == "large-jpeg" else 8)
            observed = None
            while time.monotonic() < deadline:
                if guarded(lambda: is_selected(name)):
                    frame = desktop.frame()
                    observed = witness(frame, region, specimen["colors"], specimen["minimum_separation"])
                    if observed is not None:
                        frame.save(output / f"{case}.png")
                        break
                time.sleep(0.10)
            if observed is None:
                report["failures"][case] = "expected Inspector swatches did not render"
                desktop.frame().save(output / f"failed-{case}.png")
                continue
            report["cases"][case] = {
                "member": name, **observed,
                "observed_after_selection_seconds": round(time.monotonic() - started, 3),
            }

        unsupported = manifest["unsupported"]
        # Search puts the final specimen in a visible row regardless of table height.
        keys("ctrl+f")
        wait("archive Search to take focus", lambda: guarded(focused_search))
        keys("ctrl+a")
        xdotool("type", "--clearmodifiers", "--delay", "12", unsupported["name"])
        wait("the AVIF filter query", lambda: guarded(lambda: unsupported["name"] in focused_search()))
        select(unsupported["name"])
        fallback = wait_node("unsupported image's Hex action", "View in Hex")
        wait_node("unsupported image explanation", "Preview unavailable for this file.")
        desktop.frame().save(output / "avif-fallback.png")
        click(fallback)
        wait_node("original AVIF signature in Hex", unsupported["hex_marker"], contains=True)
        wait_node("verified archive payload in Hex", "Data verified", contains=True)
        assert is_selected(unsupported["name"])
        desktop.frame().save(output / "avif-hex.png")
        report["cases"]["avif"] = {"member": unsupported["name"], "fallback": True, "hex_verified": True}
        assert archive.read_bytes() == original
        report["source_bytes_unchanged"] = True
        if report["failures"]:
            raise AssertionError(report["failures"])
        report["status"] = "passed"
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
