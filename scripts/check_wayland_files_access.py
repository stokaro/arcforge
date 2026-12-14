"""Verify Files drops a denied listing and refreshes it after access returns."""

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
from check_wayland_archive_go import wait, walk
from check_wayland_pane_replay import App, Desktop
from check_wayland_window_captions import window_state
from check_x11_archive_open_scroll import xdotool

PIN = "Pinned access folder"
OLD = "Before.zip"
NEW = "After.zip"
TITLE = "Access replay.zip — ArcForge"
MEMBER = "Archive marker.txt"
# Observe across multiple one-second directory watcher polls.
WATCH_SETTLE_SECONDS = 2.5


def make_zip(path, contents):
    with ZipFile(path, "x") as archive:
        archive.writestr(ZipInfo(MEMBER, (2026, 1, 15, 10, 30, 0)), contents)


def denied(path):
    try:
        list(path.iterdir())
    except PermissionError:
        return True
    return False


def replay(application, output, source):
    session = os.environ.get("ARCFORGE_REPLAY_SESSION")
    if session not in {"gnome", "plasma"} or not os.environ.get("WAYLAND_DISPLAY") or os.geteuid() == 0:
        raise SystemExit("Use the unprivileged disposable Wayland session from run_linux_desktop_replay.sh.")
    output.mkdir()
    folder = output / "pinned"
    folder.mkdir(mode=0o700)
    fixture = output / "Access replay.zip"
    retired = output / OLD
    pending = output / NEW
    make_zip(fixture, b"The open archive stays unchanged.\n")
    make_zip(folder / OLD, b"The cached listing initially contains this file.\n")
    make_zip(pending, b"The refreshed listing contains this file.\n")
    before = {path.name: path.read_bytes() for path in (fixture, folder / OLD, pending)}
    desktop = Desktop(scale=1)
    accessibility = pyatspi.Registry.getDesktop(0)
    with application.open("rb") as binary:
        digest = hashlib.file_digest(binary, "sha256").hexdigest()
    report = {"source": source, "binary_sha256": digest, "session": session,
              "outer_pixels": desktop.size, "status": "failed", "checks": {}}
    app = None

    def window():
        app.alive()
        return window_state(app.trace).get(TITLE, {})

    def nodes():
        workspace = next((node for node in accessibility if node.name == "arcforge"), None)
        return [node for node in walk(workspace) if node.getState().contains(pyatspi.STATE_SHOWING)] if workspace else []

    def named(name, roles):
        return next((node for node in nodes() if node.name == name and node.getRoleName() in roles), None)

    def archive_visible():
        return window().get("keyboard_focus") and named(MEMBER, {"table row"})

    def listed(name):
        return named(name, {"tree item", "list item"})

    def permission_notice():
        return next((node.name for node in nodes() if (node.name or "").startswith("Permission denied")), None)

    def require_denied_listing():
        deadline = time.monotonic() + WATCH_SETTLE_SECONDS
        while time.monotonic() < deadline:
            assert archive_visible() and permission_notice() and not listed(OLD) and not listed(NEW), (
                "The denied listing changed without the next Refresh Folder action."
            )
            time.sleep(0.1)

    def capture(name, condition):
        wait(name, condition)
        desktop.move(PARK)
        image = desktop.frame()
        assert condition(), f"The workspace changed during {name}."
        image.save(output / f"{name}.png")

    try:
        app = App(application, output / "application", desktop, fixture, favorites=((PIN, folder),))
        wait("the open archive with keyboard focus", archive_visible)
        surface = window()["surface"]
        anchor = pointer_position(desktop, app, surface, ORIGIN_PROBE)
        origin = tuple(screen - current for screen, current in zip(ORIGIN_PROBE, anchor))

        def move_to(node):
            bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            assert bounds.width > 0 and bounds.height > 0, node.name
            point = (bounds.x + min(60, bounds.width // 2), bounds.y + bounds.height // 2)
            screen_point = tuple(value + offset for value, offset in zip(point, origin))
            observed = pointer_position(desktop, app, surface, screen_point)
            assert all(abs(expected - actual) <= 1 for expected, actual in zip(point, observed)), (point, observed)

        def click(node, button):
            move_to(node)
            xdotool("mousedown", str(button))
            try:
                time.sleep(0.06)
            finally:
                xdotool("mouseup", str(button))

        def refresh_item():
            return next((node for node in nodes()
                         if node.name == "Refresh Folder" and "menu item" in node.getRoleName()
                         and node.getState().contains(pyatspi.STATE_ENABLED)), None)

        def open_refresh():
            pin = wait("the pinned folder", lambda: listed(PIN))
            click(pin, 3)
            return wait("Refresh Folder in the row menu", refresh_item)

        pin = wait("the pinned folder", lambda: listed(PIN))
        if not listed(OLD):
            click(pin, 1)
        capture("01-cached-before", lambda: archive_visible() and listed(OLD) and not listed(NEW))
        report["checks"]["cached_listing_visible"] = True

        folder.chmod(0o300)
        assert denied(folder), "The replay user can still list the restricted folder."
        report["checks"]["permission_denied_by_os"] = True
        click(open_refresh(), 1)
        capture("02-access-denied", lambda: archive_visible() and permission_notice()
                and not listed(OLD) and not listed(NEW))
        report["checks"]["denied_listing_removed_cached_row"] = True
        report["permission_notice"] = permission_notice()

        # Execute and write allow known-path renames while enumeration is still denied.
        (folder / OLD).rename(retired)
        pending.rename(folder / NEW)
        assert denied(folder)
        require_denied_listing()
        folder.chmod(0o700)
        assert not denied(folder), "The replay user cannot list the restored folder."
        require_denied_listing()
        report["checks"]["restored_listing_waited_for_manual_refresh"] = True
        refresh = open_refresh()
        desktop.frame().save(output / "03-refresh-command.png")
        assert refresh_item() and permission_notice() and not listed(OLD) and not listed(NEW)
        click(refresh, 1)

        def recovered():
            try:
                return (archive_visible() and not refresh_item() and listed(NEW)
                        and not listed(OLD) and not permission_notice())
            except GLib.Error as error:
                # AT-SPI can return a stale popup node as the menu disappears.
                if "The application no longer exists" not in error.message:
                    raise
                app.alive()
                return False

        capture("04-refreshed-listing", recovered)
        report["checks"]["refresh_showed_replacement_without_stale_row"] = True
        assert all(path.read_bytes() == before[path.name] for path in (fixture, retired, folder / NEW))
        report["checks"]["archives_unchanged"] = True
        report["wayland"] = app.scale_record()
        report["status"] = "passed"
    except (AssertionError, GLib.Error, OSError) as error:
        report["failure"] = str(error)
        with suppress(Exception):
            desktop.frame().save(output / "failure.png")
        raise
    finally:
        try:
            folder.chmod(0o700)
        finally:
            try:
                if app is not None:
                    app.close()
            finally:
                (output / "replay.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3])
