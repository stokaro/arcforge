"""Exercise the two File > Move Archive To routes with real Wayland windows."""

from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi
from gi.repository import GLib

from check_linux_archive_selection import ORIGIN_PROBE, PARK, pointer_position
from check_wayland_archive_go import editor_values, keys, wait, walk
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool

ARCHIVE = "Relocation.zip"
TITLE = f"{ARCHIVE} — ArcForge"
PICKER = f"Move “{ARCHIVE}” To"
PIN = "Pinned destination"
CHOSEN = "Chosen destination"
MEMBER = "Archive marker.txt"


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    if session not in {"gnome", "plasma"} or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("Use the disposable Wayland session from run_linux_desktop_replay.sh.")
    output.mkdir()
    pin = output / PIN
    pin.mkdir()
    chosen = pin / CHOSEN
    chosen.mkdir()
    initial = output / ARCHIVE
    pinned = pin / ARCHIVE
    destination = chosen / ARCHIVE
    with ZipFile(initial, "x") as archive:
        archive.writestr(ZipInfo(MEMBER, (2026, 1, 15, 10, 30, 0)), b"The same archive survives each move.\n")
    original = initial.read_bytes()
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    with application.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    report = {"source": source, "binary_sha256": digest, "session": session,
              "fixture_sha256": hashlib.sha256(original).hexdigest(), "outer_pixels": desktop.size,
              "status": "failed", "checks": {}}
    app = None

    def state():
        app.alive()
        return window_state(app.trace).get(TITLE, {})

    def visible(node):
        return node.getState().contains(pyatspi.STATE_SHOWING)

    def workspace_nodes():
        root = next((node for node in accessibility if node.name == "arcforge"), None)
        return walk(root) if root is not None else ()

    def workspace_shows(name, role=None):
        return any(node.name == name and (role is None or node.getRoleName() == role) and visible(node)
                   for node in workspace_nodes())

    def menu_item(name):
        return next((node for node in workspace_nodes() if node.name == name
                     and "menu" in node.getRoleName() and visible(node)
                     and node.getState().contains(pyatspi.STATE_ENABLED)), None)

    def picker_nodes():
        for program in accessibility:
            if program.name == "arcforge":
                continue
            for node in walk(program):
                if node.name == PICKER and node.getRoleName() in {"dialog", "file chooser", "frame"} and visible(node):
                    yield program.name, node

    def guarded(predicate):
        try:
            return predicate()
        except GLib.Error as error:
            if "The application no longer exists" not in error.message:
                raise
            app.alive()
            return None

    def assert_recent(expected):
        def current():
            settings = app.output / "portable" / "settings.json"
            entries = json.loads(settings.read_text()).get("recent_archives", [])
            paths = [Path(os.fsdecode(bytes.fromhex(item["value"]))) for item in entries
                     if item["encoding"] == "unix-bytes-hex"]
            return paths == [expected]

        wait(f"Open Recent to record only {expected.parent.name}", current)

    def capture(name):
        desktop.move(PARK)
        desktop.frame().save(output / f"{name}.png")

    try:
        app = App(application, output / "application", desktop, initial, favorites=((PIN, pin),))
        wait("the archive window and its marker row", lambda: guarded(
            lambda: state().get("keyboard_focus") and workspace_shows(MEMBER, "table row")))
        surface = state()["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))
        assert_recent(initial)

        def main_ready():
            window = state()
            return window.get("surface") == surface and window.get("keyboard_focus") and workspace_shows(MEMBER, "table row")

        def move_to(node):
            bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            assert bounds.width > 0 and bounds.height > 0, node.name
            point = (bounds.x + bounds.width // 2, bounds.y + bounds.height // 2)
            screen_point = tuple(value + offset for value, offset in zip(point, origin))
            arrived = pointer_position(desktop, app, surface, screen_point)
            assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, arrived)), (point, arrived)

        def invoke_move(destination_label):
            keys("alt+f")
            move = wait("the Move Archive To submenu", lambda: guarded(lambda: menu_item("Move Archive To")))
            move_to(move)
            xdotool("click", "1")
            item = wait(f"the enabled move target {destination_label}", lambda: guarded(lambda: menu_item(destination_label)))
            move_to(item)
            xdotool("click", "1")

        def active_picker():
            if not state().get("keyboard_focus"):
                return next(picker_nodes(), None)
            return None

        def wait_moved(old_path, new_path, frame, check):
            moved_status = f"Moved {ARCHIVE} to {new_path.parent.name}."
            wait(moved_status, lambda: guarded(lambda: main_ready() and workspace_shows(moved_status)
                                               and not old_path.exists() and new_path.is_file()))
            assert new_path.read_bytes() == original
            assert_recent(new_path)
            capture(frame)
            report["checks"][check] = True

        invoke_move(PIN)
        wait_moved(initial, pinned, "01-moved-to-pin", "pinned_place_reopened_same_window")

        invoke_move("Other Folder…")
        provider, _ = wait("the visible native folder chooser and focus transfer", lambda: guarded(active_picker))
        report["picker_provider"] = provider
        capture("02-native-folder-picker")
        keys("Escape")
        wait("canceled chooser to return focus to the same archive", lambda: guarded(
            lambda: main_ready() and next(picker_nodes(), None) is None))
        assert pinned.read_bytes() == original and not initial.exists() and not destination.exists()
        assert_recent(pinned)
        report["checks"]["picker_cancel_preserved_archive_path_and_focus"] = True

        invoke_move("Other Folder…")
        wait("the reopened native folder chooser", lambda: guarded(active_picker))
        if session == "gnome":
            keys("ctrl+l")
        else:
            for _ in range(12):
                current = guarded(active_picker)
                if current and guarded(lambda: list(editor_values(current[1], focused_only=True))):
                    break
                keys("Tab")
                time.sleep(0.10)
        keys("ctrl+a")
        xdotool("type", "--clearmodifiers", "--delay", "10", str(chosen))

        def typed_folder():
            current = active_picker()
            return current and str(chosen) in editor_values(current[1], focused_only=True)

        wait("the exact requested folder in the focused native field", lambda: guarded(typed_folder))

        def accept():
            return next((node for _, dialog in picker_nodes() for node in walk(dialog)
                         if node.name in {"Open", "Select", "OK", "Select Folder"}
                         and node.getRoleName() in {"push button", "button"} and visible(node)
                         and node.getState().contains(pyatspi.STATE_SENSITIVE)), None)

        button = wait("the native folder picker confirmation", lambda: guarded(accept))
        label = button.name
        actions = button.queryAction()
        for index in range(actions.nActions):
            if actions.getName(index).casefold() in {"click", "press", "activate"}:
                assert actions.doAction(index), label
                break
        else:
            assert button.getState().contains(pyatspi.STATE_DEFAULT), label
            keys("Return")
        report["picker_confirmed_with"] = label
        wait_moved(pinned, destination, "03-moved-to-chosen-folder", "chosen_folder_reopened_same_window")
        assert not initial.exists() and not pinned.exists()
        assert set(chosen.iterdir()) == {destination} and set(pin.iterdir()) == {chosen}
        report["checks"]["only_destination_remained_with_original_zip_bytes"] = True
        report["checks"]["open_recent_tracks_destination"] = True
        report["wayland"] = app.scale_record()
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
