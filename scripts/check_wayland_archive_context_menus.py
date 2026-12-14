"""Verify Linux archive context actions through native pointer and keyboard input."""

import hashlib
import json
import os
from pathlib import Path
import re
import sys
import time
from zipfile import ZipFile, ZipInfo

import pyatspi

from check_linux_archive_selection import ARCHIVE_NAME, NAMES, ORIGIN_PROBE, TITLE, pointer_position, row_nodes
from check_wayland_archive_go import keys, wait, walk
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool

SHORTCUT = re.compile(r" (?:(?:Ctrl|Shift|Alt)\+.+|F\d+|Space|Delete)$")
HANDLER = "Archive Menu Verifier"
GROUP = (NAMES[1], NAMES[3])


def register_verifier(output):
    applications = Path(os.environ["XDG_DATA_HOME"]) / "applications"
    applications.mkdir(exist_ok=True)
    script = output / "record-open-with.py"
    script.write_text('''from pathlib import Path
import json
import sys

path = Path(sys.argv[1])
reply = Path(__file__).with_name("open-with-result.json")
pending = reply.with_suffix(".pending")
pending.write_text(json.dumps({"name": path.name, "bytes": path.read_bytes().hex()}))
pending.replace(reply)
''')
    desktop_id = "org.stokaro.arcforge-menu-verifier.desktop"
    (applications / desktop_id).write_text(
        f'[Desktop Entry]\nType=Application\nName={HANDLER}\nExec="{sys.executable}" "{script}" %f\n'
        'Terminal=false\nMimeType=text/plain;\n'
    )
    # The replay launcher gives every run a fresh XDG config and data root.
    associations = Path(os.environ["XDG_CONFIG_HOME"]) / "mimeapps.list"
    associations.write_text(f"[Added Associations]\ntext/plain={desktop_id};\n")
    return output / "open-with-result.json"


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    if session not in {"gnome", "plasma"} or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("Start a disposable GNOME or Plasma session with run_linux_desktop_replay.sh.")
    output.mkdir()
    payload = {name: f"Context menu fixture: {name}\n".encode() for name in NAMES}
    fixture = output / ARCHIVE_NAME
    with ZipFile(fixture, "x") as archive:
        for name, contents in payload.items():
            archive.writestr(ZipInfo(name, (2026, 1, 15, 10, 30, 0)), contents)
    original = fixture.read_bytes()
    received = register_verifier(output)
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    with application.open("rb") as executable:
        binary = hashlib.file_digest(executable, "sha256").hexdigest()
    report = {"source": source, "binary_sha256": binary, "session": session, "outer_pixels": desktop.size,
              "fixture_sha256": hashlib.sha256(original).hexdigest(), "checks": [], "status": "failed"}
    app = None

    def workspace():
        return next((node for node in accessibility if node.name == "arcforge"), None)

    def window(dirty=False):
        app.alive()
        return window_state(app.trace).get(f"{'*' if dirty else ''}{TITLE}", {})

    def visible():
        return tuple(sorted(row_nodes(accessibility)))

    def selection():
        return tuple(sorted(name for name, row in row_nodes(accessibility).items()
                            if row.getState().contains(pyatspi.STATE_SELECTED)))

    def menu():
        root = workspace()
        return {SHORTCUT.sub("", item.name): item for item in walk(root)
                if "menu item" in item.getRoleName() and item.getState().contains(pyatspi.STATE_SHOWING)} if root else {}

    def capture(label, expected):
        filename = f"{len(report['checks']) + 1:02}-{label}.png"
        desktop.frame().save(output / filename)
        assert expected(), f"The workspace changed during capture of {label}"
        return filename

    try:
        app = App(application, output / "application", desktop, fixture)
        wait("the clean eight-row archive", lambda: visible() == NAMES and window().get("keyboard_focus"))
        surface = window()["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))

        def click(point, button=1, modifier=None):
            screen_point = tuple(value + offset for value, offset in zip(point, origin))
            actual = pointer_position(desktop, app, surface, screen_point)
            assert all(abs(expected - observed) <= 1 for expected, observed in zip(point, actual)), (point, actual)
            if modifier:
                xdotool("keydown", modifier)
            try:
                xdotool("mousedown", str(button))
                try:
                    time.sleep(0.06)
                finally:
                    xdotool("mouseup", str(button))
            finally:
                if modifier:
                    xdotool("keyup", modifier)

        def box(item):
            return item.queryComponent().getExtents(pyatspi.WINDOW_COORDS)

        def click_row(name, button=1, modifier=None):
            bounds = box(row_nodes(accessibility)[name])
            click((bounds.x + min(60, bounds.width // 2), bounds.y + bounds.height // 2), button, modifier)

        def blank(button):
            bounds = box(row_nodes(accessibility)[NAMES[-1]])
            click((bounds.x + min(60, bounds.width // 2), bounds.y + 3 * bounds.height), button)

        def click_item(title):
            node = wait(f"the enabled menu item {title}", lambda: (item if (item := menu().get(title))
                        and item.getState().contains(pyatspi.STATE_SENSITIVE) else None))
            bounds = box(node)
            click((bounds.x + bounds.width // 2, bounds.y + bounds.height // 2))

        def focus_item(title):
            for _ in range(24):
                item = menu().get(title)
                if item and item.getState().contains(pyatspi.STATE_FOCUSED):
                    return
                keys("Down")
                time.sleep(0.1)
            raise AssertionError(f"Keyboard focus did not reach {title!r}, items: {tuple(menu())}")

        def open_at_selection(route, name):
            if route == "pointer":
                click_row(name, button=3)
            else:
                keys("shift+76")  # The X keycode for F10, on both runner keymaps.

        def record_menu(label, scope, command, names):
            def expected():
                items = menu()
                return (command in items and selection() == names and
                        (("Delete Selected" in items) == (scope != "background")))
            wait(f"{scope} menu with {command}", expected)
            return capture(label, expected)

        for route in ("pointer", "keyboard"):
            click_row(GROUP[0])
            click_row(GROUP[1], modifier="Control_L")
            wait("both nonadjacent selected rows", lambda: selection() == GROUP)
            open_at_selection(route, GROUP[1])
            menu_frame = record_menu(f"{route}-group-menu", "group", "Delete Selected", GROUP)
            assert "Open in Default App" not in menu(), "The group menu exposed the single-row action"
            if route == "pointer":
                click_item("Delete Selected")
            else:
                focus_item("Delete Selected")
                keys("Return")
            survivors = tuple(name for name in NAMES if name not in GROUP)
            wait("only the selected rows deleted from the staged view", lambda: visible() == survivors and window(dirty=True))
            result_frame = capture(f"{route}-group-deleted", lambda: visible() == survivors and window(dirty=True))
            assert fixture.read_bytes() == original
            keys("ctrl+z")
            wait("Undo restores every row", lambda: visible() == NAMES and window().get("keyboard_focus"))
            report["checks"].append({"route": route, "scope": "group", "command": "Delete Selected",
                                     "affected": GROUP, "remaining": survivors, "undo_restored": visible(),
                                     "menu": menu_frame, "result": result_frame})

            click_row(NAMES[0])
            wait("one selection before opening the background menu", lambda: selection() == NAMES[:1])
            if route == "pointer":
                blank(button=3)
            else:
                blank(button=1)
                wait("a cleared selection before Shift+F10", lambda: not selection())
                keys("shift+76")
            menu_frame = record_menu(f"{route}-background-menu", "background", "Select All", ())
            if route == "pointer":
                click_item("Select All")
            else:
                focus_item("Select All")
                keys("Return")
            wait("Select All selects all eight rows", lambda: selection() == NAMES and not menu())
            result_frame = capture(f"{route}-background-select-all", lambda: selection() == NAMES and not menu())
            report["checks"].append({"route": route, "scope": "background", "command": "Select All",
                                     "affected": selection(), "menu": menu_frame, "result": result_frame})

            received.unlink(missing_ok=True)
            name = NAMES[2]
            click_row(name)
            wait("only the row to hand off", lambda: selection() == (name,))
            open_at_selection(route, name)
            parent_frame = record_menu(f"{route}-row-menu", "row", "Open With", (name,))
            if route == "pointer":
                click_item("Open With")
            else:
                focus_item("Open With")
                keys("Right")
            wait("the registered desktop handler in the submenu", lambda: HANDLER in menu() and "Delete Selected" not in menu())
            submenu_frame = capture(f"{route}-open-with-submenu", lambda: HANDLER in menu() and selection() == (name,))
            if route == "pointer":
                click_item(HANDLER)
            else:
                focus_item(HANDLER)
                keys("Return")
            wait("the selected archive member delivered to the real desktop handler", lambda: received.is_file() and not menu())
            result = json.loads(received.read_text())
            assert result == {"name": name, "bytes": payload[name].hex()}, result
            assert selection() == (name,) and visible() == NAMES and fixture.read_bytes() == original
            report["checks"].append({"route": route, "scope": "submenu", "command": HANDLER,
                                     "affected": (name,), "received_sha256": hashlib.sha256(payload[name]).hexdigest(),
                                     "menu": parent_frame, "submenu": submenu_frame})

        report["wayland"] = app.scale_record()
        report["archive_unchanged"] = fixture.read_bytes() == original
        assert report["archive_unchanged"]
        report["status"] = "passed"
    except Exception as error:
        report["failure"] = str(error)
        report["last_visible"] = visible()
        report["last_selection"] = selection()
        report["last_menu"] = list(menu())
        desktop.frame().save(output / "failure.png")
        raise
    finally:
        if app is not None:
            app.close()
        (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
