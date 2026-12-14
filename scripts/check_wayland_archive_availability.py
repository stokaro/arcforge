"""Check command availability and a per-entry method refusal on Wayland."""

from contextlib import suppress
import hashlib
import json
import os
import re
from pathlib import Path
import sys

import pyatspi
from gi.repository import GLib

from check_linux_archive_selection import ORIGIN_PROBE, PARK, pointer_position
from check_wayland_archive_go import keys, wait, walk
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool
from generate_archive_availability_fixture import MARKER, METHOD, MIXED, READABLE, SPLIT_PARTS, UNSUPPORTED, generate

READ_ONLY = "split into 3 volumes"
TOOLBAR = ("Add files", "Extract", "Save changes", "Delete selected")
MENU_ROLES = ("menu item", "check menu item", "radio menu item", "menu")
SHORTCUT = re.compile(r"(?:(?:Ctrl|Control|Shift|Alt|Super)\+)+\w+|F2|Del(?:ete)?")


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    assert session in {"gnome", "plasma"} and os.environ.get("WAYLAND_DISPLAY")
    output.mkdir()
    fixtures = output / "fixtures"
    generate(fixtures)
    originals = {path: path.read_bytes() for path in fixtures.iterdir()}
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    report = {
        "source": source, "session": session, "outer_pixels": desktop.size,
        "binary_sha256": hashlib.sha256(application.read_bytes()).hexdigest(),
        "fixtures": {path.name: hashlib.sha256(data).hexdigest() for path, data in originals.items()},
        "status": "failed", "cases": {},
    }
    app = None

    def nodes():
        app.alive()
        root = next((node for node in accessibility if node.name == "arcforge"), None)
        return walk(root) if root is not None else ()

    def guarded(predicate):
        try:
            return predicate()
        except GLib.Error as error:
            if "The application no longer exists" not in error.message:
                raise
            app.alive()
            return None

    def node_matching(name, roles=(), contains=False):
        for node in nodes():
            if roles and node.getRoleName() not in roles:
                continue
            visible_name = node.name or ""
            matches = name in visible_name if contains else name == visible_name
            if roles == MENU_ROLES and visible_name.startswith(name + " "):
                # Linux adds the shortcut to the spoken name. Match only a
                # shortcut suffix so Save cannot match Save As.
                suffix = visible_name[len(name):].replace(" ", "")
                matches = SHORTCUT.fullmatch(suffix) is not None
            if matches and node.getState().contains(pyatspi.STATE_SHOWING):
                return node
        return None

    def wait_node(description, *args, **kwargs):
        return wait(description, lambda: guarded(lambda: node_matching(*args, **kwargs)))

    def capture(label):
        desktop.move(PARK)
        desktop.frame().save(output / f"{label}.png")

    def click(node):
        bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        point = (bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
        assert bounds.width > 0 and bounds.height > 0, node.name
        screen = tuple(value + offset for value, offset in zip(point, origin))
        arrived = pointer_position(desktop, app, surface, screen)
        assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, arrived)), (point, arrived)
        xdotool("click", "1")

    def select(label):
        row = wait_node(f"the {label} row", label, ("table row",))
        click(row)
        wait(f"{label} selection", lambda: guarded(lambda: (
            (selected := node_matching(label, ("table row",))) is not None
            and selected.getState().contains(pyatspi.STATE_SELECTED)
        )))

    def verify_items(expected, roles):
        states = {}
        for label, wanted in expected.items():
            item = wait_node(f"visible {label!r} in {roles}", label, roles)
            states[label] = item.getState().contains(pyatspi.STATE_ENABLED)
            assert states[label] is wanted, (label, wanted, item.name, item.getRoleName(), item.getState().getStates())
        return states

    def menu(letter, expected, label):
        keys(f"alt+{letter}")
        states = verify_items(expected, MENU_ROLES)
        capture(label)
        keys("Escape")
        first = next(iter(expected))
        wait(f"{first} menu item to close", lambda: guarded(lambda: node_matching(first, MENU_ROLES) is None))
        return states

    def focused_workspace():
        return next((state for title, state in window_state(app.trace).items()
                     if title.endswith("ArcForge") and state.get("keyboard_focus") and state.get("surface")), None)

    try:
        for case, paths, marker, writable in (
            ("split", SPLIT_PARTS, "Field Notes", False),
            ("mixed", (MIXED,), UNSUPPORTED, True),
        ):
            current = report["cases"][case] = {}
            app = App(application, output / case, desktop, fixtures / paths[0])
            surface = wait(f"{case} workspace focus", focused_workspace)["surface"]
            anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
            origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
            if not writable:
                click(wait_node("the Info tab", "Info"))
                wait_node("the split ZIP reason", READ_ONLY, contains=True)
                capture("split-04-read-only-reason")
                current["read_only_reason_visible"] = True
            select(marker)
            expected = dict(zip(TOOLBAR, (writable, True, False, writable)))
            current["toolbar"] = verify_items(expected, ("push button", "toggle button"))
            capture(f"{case}-01-toolbar")
            current["file_menu"] = menu("f", {
                "Add Files…": writable, "Save": False, "Save As…": False,
                "Test Archive": True,
            }, f"{case}-02-file-menu")
            current["edit_menu"] = menu("e", {
                "Delete": writable, "Rename…": writable, "Select All": True,
            }, f"{case}-03-edit-menu")
            if writable:
                wait_node("the unsupported ZIP method reason", f"ZIP method {METHOD}; ArcForge reads", contains=True)
                capture("mixed-04-refusal")
                select(READABLE)
                wait_node("the exact text of the neighboring readable entry", MARKER, contains=True)
                capture("mixed-05-readable-member")
                current["preview_of_readable_member"] = True
                current["unsupported_method_explained"] = True
            app.close()
            app = None
            assert all((fixtures / name).read_bytes() == originals[fixtures / name] for name in paths)
            current["source_bytes_unchanged"] = True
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
